//! Rare enemies (#1388, Atlas 5.1.i1388, 5.3.i1388): optional, uncommon foes a player finds by
//! exploring, each recorded once in the character's adventurer's journal.
//!
//! - **Territorial**: an ordinary content spawn in its authored habitat with the ordinary aggro,
//!   leash, evade and respawn rules (its template's long respawn makes it uncommon). The world
//!   around the habitat carries its signs.
//! - **Wandering**: a content spawn that roams an authored [`RoamRoute`]: it lingers at each
//!   stop for that stop's ticks, then walks on to the next, round and round. Like a den's legs
//!   (#912) the current stop is a pure function of the zone tick, so replay and recovery store
//!   nothing: the stop is where it wanders, leashes and evades to, and an idle roamer away from it
//!   walks there around static geometry. A sleeping roamer whose old and new places no player is
//!   near is placed at each new stop as it begins, so it keeps its schedule unseen.
//! - **Recognition**: every player who earns the kill experience of a rare's life (its tapper and
//!   the tapper's eligible party, Atlas 5.3.6) records the rare in its journal: a durable
//!   character fact, once per character, guarded by the [`crate::RewardKey::Rare`] receipt for
//!   hosts that track rewards, so neither a replay, a reconnect nor a recovery records it twice.
//!   Its kill experience and loot (its authored named equipment) follow the ordinary rules of
//!   every creature life. A tick without room for the receipt records nothing (#1112); the next
//!   kill does.

use std::sync::Arc;

use crate::ai::{approach, offset};
use crate::entity::body_id;
use crate::physics::Vec3i;
use crate::snapshot::CreatureAi;
use crate::trig::yaw_from_vector;
use crate::zone::physics_error;
use crate::{CreatureId, EntityRef, PlayerId, ZoneError, ZoneSimulation};

/// Most rare encounters a zone may hold.
pub const MAX_RARES: usize = 64;
/// Most stops a roaming route may have.
pub const MAX_ROAM_STOPS: usize = 32;
/// Longest rare name, rumour or journal entry, in bytes.
pub const MAX_RARE_TEXT_BYTES: usize = 320;

/// One stop of a roaming rare's route: where it is and how long (ticks) it stays its home.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoamStop {
    /// Feet XZ in units.
    pub at: [i32; 2],
    /// Ticks this stop stays the roamer's home before the next one does.
    pub ticks: u32,
}

/// A wandering rare's round (#1388): its stops in order, the last leading back to the first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoamRoute {
    pub stops: Vec<RoamStop>,
}

impl RoamRoute {
    /// Ticks in one round.
    #[must_use]
    pub fn round_ticks(&self) -> u64 {
        self.stops.iter().map(|stop| u64::from(stop.ticks)).sum()
    }

    /// The index of the stop that is the roamer's home at `tick`.
    #[must_use]
    pub fn stop_index(&self, tick: u64) -> usize {
        let round = self.round_ticks();
        if round == 0 {
            return 0;
        }
        let mut left = tick % round;
        for (index, stop) in self.stops.iter().enumerate() {
            if left < u64::from(stop.ticks) {
                return index;
            }
            left -= u64::from(stop.ticks);
        }
        0
    }

    /// The roamer's home at `tick`.
    #[must_use]
    pub fn home(&self, tick: u64) -> [i32; 2] {
        self.stops
            .get(self.stop_index(tick))
            .map_or([0, 0], |stop| stop.at)
    }
}

/// How a rare keeps to the world.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RareHabit {
    /// It keeps to its spawn's habitat.
    Territorial,
    /// It roams its route.
    Wandering(RoamRoute),
}

/// One authored rare encounter (#1388).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RareEncounter {
    /// Stable nonzero ID: the journal's and the receipt's key.
    pub id: u32,
    pub name: String,
    /// The content spawn that is the rare, in no other group.
    pub creature: CreatureId,
    pub habit: RareHabit,
    /// What the journal says of it before the character records it: where folk say it keeps.
    pub rumour: String,
    /// The journal entry once recorded.
    pub entry: String,
}

impl RareEncounter {
    /// Its roaming route, if it wanders.
    #[must_use]
    pub const fn route(&self) -> Option<&RoamRoute> {
        match &self.habit {
            RareHabit::Territorial => None,
            RareHabit::Wandering(route) => Some(route),
        }
    }
}

impl ZoneSimulation {
    fn roam_route(&self, id: CreatureId) -> Option<&RoamRoute> {
        self.content.rare_of(id).and_then(RareEncounter::route)
    }

    /// A roaming rare's home at this tick: its current stop.
    pub(crate) fn roam_home(&self, id: CreatureId) -> Option<[i32; 2]> {
        self.roam_route(id).map(|route| route.home(self.tick))
    }

    fn idle_roamer(&self, id: CreatureId) -> Option<[i32; 2]> {
        let creature = self.creatures.get(&id)?;
        if !creature.is_alive() || !matches!(creature.ai, CreatureAi::Idle { .. }) {
            return None;
        }
        let position = self
            .world
            .body(body_id(EntityRef::Creature(id)))?
            .position();
        Some([position.x, position.z])
    }

    /// Step 2 for an idle roaming rare (#1388): away from its current stop it walks there, around
    /// static geometry, for `elapsed` ticks. `None` leaves it to wander about the stop.
    pub(crate) fn roam_step(
        &mut self,
        id: CreatureId,
        centre: [f32; 3],
        half: Vec3i,
        wander_radius: i32,
        elapsed: u16,
    ) -> Result<Option<crate::raid::Steering>, ZoneError> {
        let Some(home) = self.roam_home(id) else {
            return Ok(None);
        };
        let Some(here) = self.idle_roamer(id) else {
            return Ok(None);
        };
        if crate::reach::within_xz(here, home, wander_radius) {
            return Ok(None);
        }
        let toward = self.route_waypoint(centre, half, home, 0)?.unwrap_or(home);
        let (dx, dz) = offset(here, toward);
        Ok(Some((
            approach(
                dx,
                dz,
                0,
                crate::CREATURE_WALK_SPEED_SUBUNITS_PER_TICK,
                elapsed,
            ),
            yaw_from_vector(dx, dz),
        )))
    }

    /// Off-screen continuation (#1388): as a roaming rare's next stop begins, a sleeping idle
    /// roamer whose old and new places no player is near is placed at its new stop.
    pub(crate) fn continue_roams_offscreen(&mut self) -> Result<(), ZoneError> {
        if self.tick == 0 || self.content.rares().is_empty() {
            return Ok(());
        }
        let content = Arc::clone(&self.content);
        for rare in content.rares() {
            let Some(route) = rare.route() else {
                continue;
            };
            if route.stop_index(self.tick) == route.stop_index(self.tick - 1) {
                continue;
            }
            let id = rare.creature;
            let Some(here) = self.idle_roamer(id) else {
                continue;
            };
            let to = route.home(self.tick);
            let seen = [here, to].into_iter().any(|point| {
                self.interest
                    .player_near(point[0], point[1], crate::CREATURE_WAKE_RADIUS_UNITS)
            });
            if seen {
                continue;
            }
            let (_, template) = Self::creature_content(&content, id)?;
            let body = body_id(EntityRef::Creature(id));
            let y = self.stand_y(to[0], to[1], template.half_extents);
            self.world
                .set_position(body, Vec3i::new(to[0], y, to[1]))
                .map_err(physics_error)?;
            self.world
                .set_velocity(body, Vec3i::ZERO)
                .map_err(physics_error)?;
            if let Some(creature) = self.creatures.get_mut(&id)
                && let CreatureAi::Idle { destination, .. } = &mut creature.ai
            {
                *destination = None;
            }
        }
        Ok(())
    }

    /// The rares `player_id` recorded in its journal (#1388), by rare ID.
    #[must_use]
    pub fn recorded_rares(&self, player_id: PlayerId) -> Option<&std::collections::BTreeSet<u32>> {
        self.players.get(&player_id).map(|player| &*player.rares)
    }

    /// A player earning the kill experience of `creature`'s life records it if it is a rare not
    /// yet in its journal (#1388): once per character, guarded by its receipt.
    pub(crate) fn record_rare(
        &mut self,
        player_id: PlayerId,
        creature: CreatureId,
    ) -> Result<(), ZoneError> {
        let Some(rare) = self.content.rare_of(creature).map(|rare| rare.id) else {
            return Ok(());
        };
        let key = crate::RewardKey::Rare { rare };
        let Some(player) = self.players.get(&player_id) else {
            return Ok(());
        };
        if player.rares.contains(&rare)
            || !crate::rewards::allowed(&self.rewards, player_id, key)
            || !crate::rewards::fits(&self.rewards, 1)
        {
            return Ok(());
        }
        if let Some(player) = self.players.get_mut(&player_id) {
            player.rares.insert(rare);
        }
        crate::rewards::record(&mut self.rewards, player_id, key)
    }
}

/// Whether `to` is a wander point of the roaming rare `member` around any of its stops, for
/// recovery.
pub(crate) fn is_roam_wander_point(
    content: &crate::ZoneContent,
    member: CreatureId,
    to: [i32; 2],
    radius: i32,
) -> bool {
    content
        .rare_of(member)
        .and_then(RareEncounter::route)
        .is_some_and(|route| {
            route
                .stops
                .iter()
                .any(|stop| crate::ai::is_wander_point(stop.at, to, radius))
        })
}

#[cfg(test)]
mod tests {
    use super::{RoamRoute, RoamStop};

    #[test]
    fn a_round_walks_its_stops_in_order_and_starts_again() {
        let route = RoamRoute {
            stops: vec![
                RoamStop {
                    at: [0, 0],
                    ticks: 10,
                },
                RoamStop {
                    at: [100, 0],
                    ticks: 5,
                },
            ],
        };
        assert_eq!(route.round_ticks(), 15);
        assert_eq!(route.home(0), [0, 0]);
        assert_eq!(route.home(9), [0, 0]);
        assert_eq!(route.home(10), [100, 0]);
        assert_eq!(route.home(14), [100, 0]);
        assert_eq!(route.home(15), [0, 0]);
    }
}
