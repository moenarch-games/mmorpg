//! The Rogue's Smoke Bomb (#949, Atlas 5.2.i949-5): a thrown cloud that hides its thrower from
//! the creatures inside it.
//!
//! - **The throw**: the bomb is lobbed like a venom flask ([`crate::ProjectileKind::Smoke`]) and
//!   shatters on the first thing it meets. Where it bursts, a [`SmokeCloud`] of the ability's
//!   radius stands for its duration; the burst stays visible for as long, which is how both
//!   clients draw the cloud.
//! - **The rule**: a living creature whose body centre lies inside a cloud (XZ, the boundary
//!   counts) does not take the cloud's thrower for its target. Its threat on the thrower stays on
//!   its table, unseen: it fights whoever else it has threat on, and with nobody else it stands
//!   where it is, engaged, instead of chasing, swinging or evading home. It takes the thrower
//!   back as soon as it walks out of the cloud, the cloud runs out, or the thrower damages it
//!   (which releases it from every cloud of that thrower). Other players, and creatures outside
//!   the cloud, are untouched.
//!
//! No stealth or perception system and no new resource: only the threat leader a creature acts
//! on changes. Standing clouds are canonical zone state, so snapshots, replay and recovery
//! continue them; none standing stores nothing.

use crate::{CreatureId, EntityRef, PlayerId, ZoneError, ZoneSimulation};

/// Most clouds a zone holds at once; a new one past it replaces the oldest.
pub const MAX_SMOKE_CLOUDS: usize = 16;
/// Most creatures one cloud remembers releasing; one struck past it stays released only by
/// leaving the cloud.
pub const MAX_SMOKE_RELEASED: usize = 16;

/// A standing smoke cloud (#949), canonical.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmokeCloud {
    /// The player it hides.
    pub caster: PlayerId,
    /// Where it burst, whole units.
    pub centre: [i32; 3],
    /// Its radius in units.
    pub radius: i32,
    /// The tick it is gone.
    pub until: u64,
    /// Creatures the caster has damaged since it burst, which see the caster through it, in
    /// ascending ID order; at most [`MAX_SMOKE_RELEASED`].
    pub released: Vec<CreatureId>,
}

impl SmokeCloud {
    /// Whether it hides `caster` from the creature `id` standing at `here` (XZ).
    fn hides(&self, caster: PlayerId, id: CreatureId, here: [i32; 2]) -> bool {
        self.caster == caster
            && crate::reach::within_xz([self.centre[0], self.centre[2]], here, self.radius)
            && self.released.binary_search(&id).is_err()
    }
}

impl ZoneSimulation {
    /// The standing smoke clouds (#949), oldest first.
    #[must_use]
    pub fn smoke_clouds(&self) -> &[SmokeCloud] {
        &self.smoke
    }

    /// A Smoke Bomb thrown by `caster` bursts at `centre` (#949): a cloud of `radius` stands
    /// there for `duration` ticks from `now`.
    pub(crate) fn raise_smoke(
        &mut self,
        caster: PlayerId,
        centre: [i32; 3],
        radius: i32,
        duration: u16,
        now: u64,
    ) {
        if self.smoke.len() >= MAX_SMOKE_CLOUDS {
            self.smoke.remove(0);
        }
        self.smoke.push(SmokeCloud {
            caster,
            centre,
            radius,
            until: now.saturating_add(u64::from(duration)),
            released: Vec::new(),
        });
    }

    /// The creature `id` standing at `here` (XZ) acts on this threat leader (#949): the highest
    /// threat it can see, ties to the lowest entity, skipping every player a cloud around it
    /// hides from it. Without standing clouds it is its plain threat leader.
    pub(crate) fn seen_threat_leader(&self, id: CreatureId, here: [i32; 2]) -> Option<EntityRef> {
        let creature = self.creatures.get(&id)?;
        if self.smoke.is_empty() {
            return creature.top_threat();
        }
        crate::creature::top_threat_of(
            creature
                .threat
                .iter()
                .filter(|entry| !self.smoke_hides(id, here, entry.entity)),
        )
    }

    /// Whether a cloud hides `entity` from creature `id` standing at `here` (XZ) (#949).
    pub(crate) fn smoke_hides(&self, id: CreatureId, here: [i32; 2], entity: EntityRef) -> bool {
        let EntityRef::Player(player) = entity else {
            return false;
        };
        self.smoke.iter().any(|cloud| cloud.hides(player, id, here))
    }

    /// Whether every unit on creature `id`'s threat table is hidden from it by smoke (#949): it
    /// has lost its targets rather than run out of them, so it holds instead of evading.
    pub(crate) fn smoke_blinds(&self, id: CreatureId, here: [i32; 2]) -> bool {
        if self.smoke.is_empty() {
            return false;
        }
        self.creatures.get(&id).is_some_and(|creature| {
            !creature.threat.is_empty()
                && creature
                    .threat
                    .iter()
                    .all(|entry| self.smoke_hides(id, here, entry.entity))
        })
    }

    /// [`Self::seen_threat_leader`] of creature `id` where it stands now.
    pub(crate) fn smoke_view(&self, id: CreatureId) -> Option<EntityRef> {
        if self.smoke.is_empty() {
            return self.creatures.get(&id)?.top_threat();
        }
        self.seen_threat_leader(id, self.smoke_xz(id)?)
    }

    /// [`Self::smoke_hides`] for creature `id` where it stands now.
    pub(crate) fn smoke_hides_now(&self, id: CreatureId, entity: EntityRef) -> bool {
        !self.smoke.is_empty()
            && self
                .smoke_xz(id)
                .is_some_and(|here| self.smoke_hides(id, here, entity))
    }

    /// Where creature `id` stands (XZ), alive or as a corpse.
    fn smoke_xz(&self, id: CreatureId) -> Option<[i32; 2]> {
        let creature = self.creatures.get(&id)?;
        let [x, _, z] = self.creature_position(id, creature).ok().flatten()?;
        Some([x, z])
    }

    /// `caster` damaged creature `id` (#949): it sees the caster through every cloud of theirs.
    pub(crate) fn release_from_smoke(&mut self, caster: PlayerId, id: CreatureId) {
        for cloud in &mut self.smoke {
            if cloud.caster == caster
                && cloud.released.len() < MAX_SMOKE_RELEASED
                && let Err(index) = cloud.released.binary_search(&id)
            {
                cloud.released.insert(index, id);
            }
        }
    }

    /// Tick step (#949): clouds that ran out are gone.
    pub(crate) fn advance_smoke(&mut self, now: u64) {
        if !self.smoke.is_empty() {
            self.tick_work.smoke_clouds_visited += self.smoke.len();
            self.smoke.retain(|cloud| now < cloud.until);
        }
    }

    /// Canonical standing clouds, oldest first.
    pub(crate) fn canonical_smoke(&self) -> Vec<SmokeCloud> {
        self.smoke.clone()
    }

    /// Restores the standing clouds from a snapshot taken at `tick`.
    pub(crate) fn restore_smoke(
        &mut self,
        clouds: &[SmokeCloud],
        tick: u64,
    ) -> Result<(), ZoneError> {
        let longest = crate::ability::smoke_bomb_ticks();
        if clouds.len() > MAX_SMOKE_CLOUDS
            || clouds.iter().any(|cloud| {
                cloud.radius <= 0
                    || cloud.until <= tick
                    || cloud.until > tick.saturating_add(u64::from(longest))
                    || cloud.released.len() > MAX_SMOKE_RELEASED
                    || cloud.released.windows(2).any(|pair| pair[0] >= pair[1])
            })
        {
            return Err(ZoneError::new("snapshot smoke clouds are invalid"));
        }
        self.smoke = clouds.to_vec();
        Ok(())
    }
}
