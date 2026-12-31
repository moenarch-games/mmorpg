//! A creature gives up on a target it cannot reach (#1882, Atlas 5.2.i1882).
//!
//! Aggro and the chase measure distance on the map alone, so a wolf above a cliff would engage a
//! player at its foot and press against the edge for good. Two rules end that:
//!
//! - **Passive aggro looks at height too.** A creature that fights on the ground and up close
//!   notices only players within [`AGGRO_HEIGHT_UNITS`] above or below its feet. Its family joins
//!   its fight unless the target stands that far above or below the helper across ground too
//!   steep to walk: a pack on a hillside still comes together. Damage turns a creature on its
//!   attacker from any height.
//! - **An engaged creature gives up** once it was [`PURSUIT_GIVE_UP_TICKS`] without reaching its
//!   target or getting on toward it. The target leaves its threat table: the next one gets a
//!   short chance ([`SECOND_CHANCE_TICKS`]), and with none left the creature evades home the way
//!   it does past its leash. It remembers the spot for [`GIVEN_UP_TICKS`]: whoever stands within
//!   [`GIVEN_UP_RADIUS_UNITS`] of it is not noticed, and a shot from there sends it home again
//!   at once instead of starting another chase.
//!
//! **What counts.** [`ZoneSimulation::watch_pursuit`] looks every [`PURSUIT_CHECK_TICKS`], each
//! creature on its own tick. The target is reached when an attack could begin on it: inside the
//! creature's reach on the map with the two bodies' heights overlapping, or inside the range of
//! its bolt, and in sight either way; a blow that lands shows it too. Walking toward the target,
//! straight or along a route round an obstacle, takes the time back that standing cost. Time held
//! by a root, a stun or a throw, spent in an attack or a cast, in a patrol role's step or waiting
//! behind another creature does not count.
//!
//! Fliers, swimmers and bosses keep their own rules: they set their own height, stay in their
//! water, or run an authored encounter.

use crate::creature::CreatureState;
use crate::physics::Vec3i;
use crate::reach::within_xz;
use crate::snapshot::CreatureAi;
use crate::trig::{self, yaw_from_vector};
use crate::{
    AbilityEffect, AuraKind, CreatureId, CreatureTemplate, EntityRef, ZoneError, ZoneSimulation,
};

/// How far above or below its feet a creature that fights on the ground notices a player (3 m).
pub const AGGRO_HEIGHT_UNITS: i32 = 300;
/// How long an engaged creature goes without reach or headway before it gives its target up.
pub const PURSUIT_GIVE_UP_TICKS: u16 = crate::ticks_from_ms(5_000);
/// The ticks between two looks at a creature's pursuit.
pub const PURSUIT_CHECK_TICKS: u16 = crate::ticks_from_ms(200);
/// What the next target on its table gets to prove itself after one was given up.
const SECOND_CHANCE_TICKS: u16 = crate::ticks_from_ms(1_000);
/// How long a creature remembers a spot it could not reach.
const GIVEN_UP_TICKS: u64 = crate::ticks_from_ms(60_000) as u64;
/// How far a player moves from such a spot to be worth another try.
const GIVEN_UP_RADIUS_UNITS: i32 = 300;
/// The spots one creature remembers; past them it forgets the oldest.
pub const MAX_GIVEN_UP: usize = 8;
/// How far ahead another creature stands in the way.
const QUEUE_UNITS: f32 = 100.0;

/// A spot where a creature could not reach its target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GivenUp {
    /// The target's body centre, units.
    pub at: [i32; 3],
    /// The tick from which it is worth another try.
    pub until: u64,
}

impl GivenUp {
    fn covers(&self, at: [i32; 3], now: u64) -> bool {
        now < self.until
            && within_xz(
                [self.at[0], self.at[2]],
                [at[0], at[2]],
                GIVEN_UP_RADIUS_UNITS,
            )
            && self.at[1].abs_diff(at[1]) <= GIVEN_UP_RADIUS_UNITS.unsigned_abs()
    }
}

/// How a creature's chase is going. Canonical, so a restored fight gives up on the same tick.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Pursuit {
    /// The unit it chased at the last look, only while engaged.
    pub target: Option<EntityRef>,
    /// Ticks without reach or headway, only while engaged; under [`PURSUIT_GIVE_UP_TICKS`].
    pub stalled: u16,
    /// The spots it gave up on, oldest first; at most [`MAX_GIVEN_UP`].
    pub given_up: Vec<GivenUp>,
}

impl Pursuit {
    /// A creature that chases nobody and gave nobody up.
    pub(crate) const REST: Self = Self {
        target: None,
        stalled: 0,
        given_up: Vec::new(),
    };

    /// The chase is over or a new one begins; the spots it gave up on stay known.
    pub(crate) const fn rest(&mut self) {
        self.target = None;
        self.stalled = 0;
    }

    /// Whether it gave up on the spot `at` a while ago.
    fn gave_up(&self, at: [i32; 3], now: u64) -> bool {
        self.given_up.iter().any(|spot| spot.covers(at, now))
    }

    fn remember(&mut self, at: [i32; 3], now: u64) {
        self.given_up.retain(|spot| now < spot.until);
        if self.given_up.len() >= MAX_GIVEN_UP {
            self.given_up.remove(0);
        }
        self.given_up.push(GivenUp {
            at,
            until: now + GIVEN_UP_TICKS,
        });
    }

    /// Its canonical form at tick `now`: a living creature's running chase and the spots still
    /// known. Anything else has no effect.
    pub(crate) fn canonical(creature: &CreatureState, now: u64) -> Option<Self> {
        if !creature.is_alive() {
            return None;
        }
        let known = &creature.pursuit;
        let engaged = creature.ai == CreatureAi::Engaged;
        let pursuit = Self {
            target: known.target.filter(|_| engaged),
            stalled: if engaged { known.stalled } else { 0 },
            given_up: known
                .given_up
                .iter()
                .copied()
                .filter(|spot| now < spot.until)
                .collect(),
        };
        (pursuit != Self::REST).then_some(pursuit)
    }

    /// Whether a recovered pursuit of `creature` is reachable at tick `now`.
    fn is_valid(&self, creature: &CreatureState, now: u64) -> bool {
        creature.is_alive()
            && *self != Self::REST
            && (creature.ai == CreatureAi::Engaged || (self.target.is_none() && self.stalled == 0))
            && self.stalled < PURSUIT_GIVE_UP_TICKS
            && self.given_up.len() <= MAX_GIVEN_UP
            && self
                .given_up
                .windows(2)
                .all(|pair| pair[0].until <= pair[1].until)
            && self
                .given_up
                .iter()
                .all(|spot| now < spot.until && spot.until <= now + GIVEN_UP_TICKS)
    }
}

/// The half height of a unit creatures fight.
pub(crate) const fn half_height(target: EntityRef) -> i32 {
    match target {
        EntityRef::Minion(_) => crate::MINION_HALF_EXTENTS_UNITS[1],
        EntityRef::Player(_) | EntityRef::Creature(_) | EntityRef::Npc(_) => {
            crate::PLAYER_HALF_EXTENTS_UNITS[1]
        }
    }
}

/// The heights at which a creature notices or joins against a unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HeightBand {
    /// Every height.
    Any,
    /// Within [`AGGRO_HEIGHT_UNITS`] of its own.
    Level,
    /// Any but [`AGGRO_HEIGHT_UNITS`] up or down a cliff.
    Cliff,
}

/// What one look at a chase found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Headway {
    /// An attack on the target could begin.
    Reaches,
    /// It is getting on toward the target.
    Closes,
    /// Something other than the way holds it up.
    Excused,
    /// It stands there, unable to reach the target.
    Stalls,
}

impl ZoneSimulation {
    /// Whether creature `id` minds the height of what it notices: one that fights on the ground,
    /// up close and outside an authored encounter.
    fn minds_height(&self, id: CreatureId, template: &CreatureTemplate) -> bool {
        Self::gives_up(&self.content, template) && self.bolt_reach(id, template).is_none()
    }

    /// The heights at which creature `id` notices a player by itself.
    pub(crate) fn notice_band(&self, id: CreatureId, template: &CreatureTemplate) -> HeightBand {
        if self.minds_height(id, template) {
            HeightBand::Level
        } else {
            HeightBand::Any
        }
    }

    /// The heights at which creature `id` joins its family's fight.
    pub(crate) fn assist_band(&self, id: CreatureId, template: &CreatureTemplate) -> HeightBand {
        if self.minds_height(id, template) {
            HeightBand::Cliff
        } else {
            HeightBand::Any
        }
    }

    /// Whether a creature of `template` gives up on a target it cannot reach.
    fn gives_up(content: &crate::ZoneContent, template: &CreatureTemplate) -> bool {
        !template.family.flies() && !template.family.swims() && content.boss(template.id).is_none()
    }

    /// Whether creature `id`, a body of half height `half` centred on `here`, passes over a unit
    /// of half height `tall` centred on `at`: outside its `band` of heights, or on a spot it gave
    /// up on.
    pub(crate) fn passes_over(
        &self,
        id: CreatureId,
        band: HeightBand,
        (here, half): ([i32; 3], i32),
        (at, tall): ([i32; 3], i32),
    ) -> bool {
        let feet = [here[1].saturating_sub(half), at[1].saturating_sub(tall)];
        let rise = i32::try_from(feet[0].abs_diff(feet[1])).unwrap_or(i32::MAX);
        let outside = match band {
            HeightBand::Any => false,
            HeightBand::Level => rise > AGGRO_HEIGHT_UNITS,
            // 45 degrees is the steepest ground anything walks.
            HeightBand::Cliff => {
                rise > AGGRO_HEIGHT_UNITS && within_xz([here[0], here[2]], [at[0], at[2]], rise)
            }
        };
        outside
            || self
                .creatures
                .get(&id)
                .is_some_and(|creature| creature.pursuit.gave_up(at, self.tick))
    }

    /// How far creature `id` shoots, if it has a bolt it may cast.
    fn bolt_reach(&self, id: CreatureId, template: &CreatureTemplate) -> Option<i32> {
        // Under the fresh rules only a foe with an authored wind-up casts (#1916).
        if self
            .content
            .foe(template.id)
            .is_some_and(|kind| kind.special.is_none())
        {
            return None;
        }
        let ability = self.content.creature_ability_of(id, template.id)?;
        let ability = crate::ability_by_id(ability)?;
        matches!(ability.effect, AbilityEffect::Bolt { .. })
            .then(|| ability.range.reach())
            .flatten()
    }

    /// Creature `id`'s own blow landed: it reaches what it fights.
    pub(crate) fn pursuit_landed(&mut self, id: CreatureId) {
        if self
            .creatures
            .get(&id)
            .is_some_and(|creature| creature.pursuit.stalled > 0)
            && let Some(creature) = self.creatures.get_mut(&id)
        {
            creature.pursuit.stalled = 0;
        }
    }

    /// One look at engaged creature `id`'s chase, on its own tick of every
    /// [`PURSUIT_CHECK_TICKS`]: takes a target it cannot reach off its threat table.
    pub(crate) fn watch_pursuit(
        &mut self,
        id: CreatureId,
        template: &CreatureTemplate,
    ) -> Result<(), ZoneError> {
        if !(self.tick + u64::from(id.get())).is_multiple_of(u64::from(PURSUIT_CHECK_TICKS))
            || !Self::gives_up(&self.content, template)
            || self
                .creatures
                .get(&id)
                .is_none_or(|creature| creature.ai != CreatureAi::Engaged)
        {
            return Ok(());
        }
        self.tick_work.pursuit_checks += 1;
        self.drop_known_unreachable(id, template)?;
        // Smoke may hide them all: it holds, and nothing counts.
        let Some(target) = self.smoke_view(id).filter(|&unit| self.stands(unit)) else {
            return Ok(());
        };
        let headway = self.headway(id, template, target)?;
        let at = self.unit_position(target)?;
        let now = self.tick;
        let Some(creature) = self.creatures.get_mut(&id) else {
            return Ok(());
        };
        let pursuit = &mut creature.pursuit;
        // A new target: it has not had a tick to turn to it.
        let fresh = pursuit.target.replace(target) != Some(target);
        match headway {
            Headway::Reaches => pursuit.stalled = 0,
            Headway::Closes => {
                pursuit.stalled = pursuit.stalled.saturating_sub(PURSUIT_CHECK_TICKS);
            }
            Headway::Excused => {}
            Headway::Stalls if fresh => {}
            Headway::Stalls => pursuit.stalled += PURSUIT_CHECK_TICKS,
        }
        if pursuit.stalled >= PURSUIT_GIVE_UP_TICKS {
            pursuit.remember(at, now);
            pursuit.target = None;
            pursuit.stalled = PURSUIT_GIVE_UP_TICKS - SECOND_CHANCE_TICKS;
            creature.threat.retain(|entry| entry.entity != target);
        }
        Ok(())
    }

    /// Takes every unit that stands on a spot creature `id` gave up on, still out of its reach,
    /// off its threat table: shots from there never hold it in a fight.
    fn drop_known_unreachable(
        &mut self,
        id: CreatureId,
        template: &CreatureTemplate,
    ) -> Result<(), ZoneError> {
        let mut after = None;
        while let Some(creature) = self.creatures.get(&id)
            && !creature.pursuit.given_up.is_empty()
            && let Some(unit) = creature
                .threat
                .iter()
                .map(|entry| entry.entity)
                .find(|&unit| after.is_none_or(|after| unit > after))
        {
            after = Some(unit);
            if !self.stands(unit) {
                continue;
            }
            let at = self.unit_position(unit)?;
            if creature.pursuit.gave_up(at, self.tick)
                && !self.could_strike(id, template, unit)?
                && let Some(creature) = self.creatures.get_mut(&id)
            {
                creature.threat.retain(|entry| entry.entity != unit);
            }
        }
        Ok(())
    }

    /// Whether a unit on a threat table has a body to chase; a minion's may be gone (#295).
    fn stands(&self, unit: EntityRef) -> bool {
        self.world.body(crate::entity::body_id(unit)).is_some()
    }

    /// Whether an attack of creature `id` on `target` could begin where they stand.
    fn could_strike(
        &self,
        id: CreatureId,
        template: &CreatureTemplate,
        target: EntityRef,
    ) -> Result<bool, ZoneError> {
        let source = EntityRef::Creature(id);
        let here = self.unit_position(source)?;
        let to = self.unit_position(target)?;
        let (from, at) = ([here[0], here[2]], [to[0], to[2]]);
        let reach = self.foe_rules(id).map_or_else(
            || {
                let leap = crate::lunge(template.family).map_or(0, |lunge| lunge.leap_units);
                crate::ai::creature_reach(template, target) + leap
            },
            |foe| foe.reach,
        );
        let level = here[1].abs_diff(to[1])
            <= (template.half_extents[1] + half_height(target)).unsigned_abs();
        let strikes = (level && within_xz(from, at, reach))
            || self
                .bolt_reach(id, template)
                .is_some_and(|reach| within_xz(from, at, reach));
        Ok(strikes && !self.combat_blocked(source, target) && self.sight_between(here, to))
    }

    /// How creature `id`'s chase of `target` is going.
    fn headway(
        &self,
        id: CreatureId,
        template: &CreatureTemplate,
        target: EntityRef,
    ) -> Result<Headway, ZoneError> {
        if self.could_strike(id, template, target)? {
            return Ok(Headway::Reaches);
        }
        let unit = EntityRef::Creature(id);
        let Some(creature) = self.creatures.get(&id) else {
            return Ok(Headway::Excused);
        };
        let body = self
            .world
            .body(crate::entity::body_id(unit))
            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?;
        let here = body.position();
        let to = self.unit_position(target)?;
        let speed = crate::aura::speed_percent(&creature.auras);
        let lunge = crate::lunge(template.family);
        let held = speed == 0
            || crate::aura::has_kind(&creature.auras, AuraKind::Stun)
            || self.hold(unit).is_some()
            || self
                .forced
                .get(&unit)
                .is_some_and(|forced| forced.moving.is_some());
        let busy = creature.cast.is_some()
            || creature.attack.is_some()
            || creature.winded > 0
            || self.foe_busy(id)
            || lunge.is_some_and(|lunge| crate::ai::recovering(creature, template, lunge));
        let bait = self
            .content
            .creature_spawn(id)
            .and_then(|spawn| self.lure_bearing(id, spawn.template, [here.x, here.z]));
        if held || busy || bait.is_some() {
            return Ok(Headway::Excused);
        }
        // What the last step made of its stride, along its heading (a route's next corner) or
        // straight at the target: sliding along an edge under which the target walks is neither.
        let stride = self.foe_rules(id).map_or_else(
            || {
                lunge.map_or(crate::CREATURE_RUN_SPEED_SUBUNITS_PER_TICK, |lunge| {
                    lunge.approach_speed
                })
            },
            |foe| foe.speed,
        );
        let headway = i64::from(crate::aura::scale_velocity([stride, 0], speed)[0] / 4).max(1);
        let velocity = body.velocity();
        let along = |yaw: u16| {
            let (x, z) = trig::direction(yaw);
            (i64::from(velocity.x) * i64::from(x) + i64::from(velocity.z) * i64::from(z))
                / i64::from(trig::TRIG_ONE)
        };
        let (dx, dz) = crate::ai::offset([here.x, here.z], [to[0], to[2]]);
        let bearing = yaw_from_vector(dx, dz);
        if along(creature.facing) >= headway || bearing.is_some_and(|yaw| along(yaw) >= headway) {
            return Ok(Headway::Closes);
        }
        // A patrol role (#911) falls back or flanks on purpose.
        let moving = i64::from(velocity.x).pow(2) + i64::from(velocity.z).pow(2) >= headway.pow(2);
        if moving && self.content.patrol_member(id).is_some() {
            return Ok(Headway::Excused);
        }
        if bearing.is_some_and(|yaw| self.waits_behind_another(id, yaw)) {
            return Ok(Headway::Excused);
        }
        Ok(Headway::Stalls)
    }

    /// Whether another creature stands in creature `id`'s way toward `yaw`: a pack that crowds
    /// one target waits for room there.
    fn waits_behind_another(&self, id: CreatureId, yaw: u16) -> bool {
        let Some(body) = self
            .world
            .body(crate::entity::body_id(EntityRef::Creature(id)))
        else {
            return false;
        };
        let (here, half): (_, Vec3i) = (body.position(), body.half_extents());
        let (x, z) = trig::direction(yaw);
        #[allow(clippy::cast_precision_loss)]
        let ahead = [x, z].map(|axis| axis as f32 / trig::TRIG_ONE as f32 * QUEUE_UNITS);
        self.world
            .cast_shape(
                body.exact_position(),
                half,
                [ahead[0], 0.0, ahead[1]],
                |hit| {
                    let Some(EntityRef::Creature(other)) = crate::entity::entity_of(hit) else {
                        return false;
                    };
                    // Beside it or behind it is not in its way: of two at an edge one always counts.
                    other != id
                        && self.world.body(hit).is_some_and(|other| {
                            let (dx, dz) = crate::ai::offset(
                                [here.x, here.z],
                                [other.position().x, other.position().z],
                            );
                            yaw_from_vector(dx, dz).is_some_and(|toward| {
                                toward.wrapping_sub(yaw).cast_signed().unsigned_abs()
                                    < trig::YAW_QUARTER_TURN / 2
                            })
                        })
                },
            )
            .is_some()
    }

    /// Every creature's pursuit that is not at rest, in creature-ID order (canonical).
    pub(crate) fn canonical_pursuits(&self) -> Vec<(CreatureId, Pursuit)> {
        self.creatures
            .iter()
            .filter_map(|(&id, creature)| {
                Pursuit::canonical(creature, self.tick).map(|pursuit| (id, pursuit))
            })
            .collect()
    }

    /// The pursuits of a snapshot, onto the restored creatures.
    pub(crate) fn restore_pursuits(
        &mut self,
        pursuits: Vec<(CreatureId, Pursuit)>,
    ) -> Result<(), ZoneError> {
        if pursuits.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
            return Err(ZoneError::new("snapshot pursuits are out of order"));
        }
        let now = self.tick;
        for (id, pursuit) in pursuits {
            let creature = self
                .creatures
                .get_mut(&id)
                .filter(|creature| pursuit.is_valid(creature, now))
                .ok_or_else(|| ZoneError::new("snapshot pursuit is inconsistent"))?;
            creature.pursuit = pursuit;
        }
        Ok(())
    }
}
