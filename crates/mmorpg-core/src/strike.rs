//! Directed strikes (#154): the Warden's pointer-aimed execution mode of
//! Heroic Strike. The client submits facing and a high/middle/low,
//! left/centre/right aim; the zone resolves which eligible unit the sword's
//! physical sweep covers (Atlas 5.2.27, 5.2.53).
//!
//! **Coverage** is a horizontal arc and a vertical band:
//!
//! - the arc is centred on the strike facing turned [`STRIKE_SIDE_OFFSET`]
//!   (25°) toward the aimed side and spans [`STRIKE_ARC_HALF_WIDTH`] either way,
//!   so a side arc also covers a unit straight ahead (#884); it reaches
//!   [`PLAYER_REACH_UNITS`] (XZ centre distance), the same melee reach as the
//!   selected-target strike;
//! - the band is a height range above the Warden's feet ([`StrikeHeight`]);
//!   a unit is covered when its physics body's vertical extent overlaps
//!   it, so a high slash passes over a wolf and a low one under nothing;
//! - static content colliders block the sweep through the physics world
//!   ray query that line of sight uses.
//!
//! The nearest covered living unit (ties in `EntityRef` order) takes the
//! ability's weapon-strike damage; an immediate strike does not cleave. A timed
//! swing (#679), as in Greyhaven, strikes every unit its slices cover, up to
//! [`crate::SWING_HITS`] (#909). A sweep that covers
//! nobody still swings: it pays the shared Rage cost and starts the shared
//! global cooldown like the selected-target mode (one ability, Atlas 5.2.53),
//! and reports a whiff.

use crate::ability::{AbilityEffect, AbilityId, ids};
use crate::physics::Vec3i;
use crate::reach::xz_distance_squared;
use crate::trig::YAW_QUARTER_TURN;
use crate::unit::PLAYER_REACH_UNITS;
use crate::{EntityRef, PLAYER_HALF_EXTENTS_UNITS, PlayerId, ZoneError, ZoneSimulation};

/// Half the horizontal arc one directed strike sweeps (30°).
pub const STRIKE_ARC_HALF_WIDTH: u16 = YAW_QUARTER_TURN / 3;
/// How far a side strike's arc turns from the facing toward its side (25°): less than the
/// half-width, so left and right sweeps overlap the centre line (#884).
pub const STRIKE_SIDE_OFFSET: u16 = 4_551;

/// Which way the sword sweeps relative to the strike facing.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum StrikeSide {
    Left,
    Centre,
    Right,
}

impl StrikeSide {
    /// Wire and canonical code: 0 left, 1 centre, 2 right.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Left => 0,
            Self::Centre => 1,
            Self::Right => 2,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Left),
            1 => Some(Self::Centre),
            2 => Some(Self::Right),
            _ => None,
        }
    }

    /// The arc's centre yaw for a strike facing `facing`; the character's
    /// right is `facing - 90°`, like strafing.
    #[must_use]
    pub const fn arc_centre(self, facing: u16) -> u16 {
        match self {
            Self::Left => facing.wrapping_add(STRIKE_SIDE_OFFSET),
            Self::Centre => facing,
            Self::Right => facing.wrapping_sub(STRIKE_SIDE_OFFSET),
        }
    }
}

/// How high the sword sweeps.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum StrikeHeight {
    Low,
    Middle,
    High,
}

impl StrikeHeight {
    /// Wire and canonical code: 0 low, 1 middle, 2 high.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Middle => 1,
            Self::High => 2,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Low),
            1 => Some(Self::Middle),
            2 => Some(Self::High),
            _ => None,
        }
    }

    /// The inclusive height band above the striker's feet, in units, that
    /// the blade covers. A Warden stands 180 units tall.
    #[must_use]
    pub const fn band(self) -> [i32; 2] {
        match self {
            Self::Low => [0, 60],
            Self::Middle => [60, 130],
            Self::High => [130, 200],
        }
    }
}

/// The aimed direction of one directed strike.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct StrikeAim {
    pub side: StrikeSide,
    pub height: StrikeHeight,
}

impl StrikeAim {
    #[must_use]
    pub const fn new(side: StrikeSide, height: StrikeHeight) -> Self {
        Self { side, height }
    }
}

/// Whether `ability` has a directed execution mode: only Heroic Strike.
#[must_use]
pub const fn has_directed_mode(ability: AbilityId) -> bool {
    ability.get() == ids::HEROIC_STRIKE.get()
}

impl ZoneSimulation {
    /// Validates and resolves one directed strike of `ability`; in a zone
    /// with timed combat (#679) it begins a timed swing instead. Validation
    /// is the selected-target order (class, learned, alive, stunned,
    /// casting, cooldowns, resource) with "has a directed mode" after
    /// learned; coverage replaces the target and range checks.
    pub(crate) fn directed_strike(
        &mut self,
        player_id: PlayerId,
        ability: u32,
        facing: u16,
        aim: StrikeAim,
        now: u64,
    ) -> Result<crate::casting::Refusal, ZoneError> {
        // A timed swing (#679) runs to its end before the next begins.
        let timed = self.content.timed_combat();
        if timed.is_some()
            && self
                .players
                .get(&player_id)
                .is_some_and(|player| player.swing.is_some())
        {
            return Ok(Some((crate::ErrorCode::NotReady, None)));
        }
        // An edge out of a landing may answer the strike (#413).
        let follow_up = self.follow_up_of(player_id, crate::action::ActionInput::WardenMelee);
        let waive = follow_up
            .as_ref()
            .is_some_and(|follow_up| follow_up.has(crate::action::Effect::IgnoreGlobalCooldown));
        self.update_player(player_id, |player| player.combo = None);
        let ability = match self.ready_ability(player_id, ability, true, waive) {
            None => return Ok(None),
            Some(Err(code)) => return Ok(Some((code, None))),
            Some(Ok(ability)) => ability,
        };
        let global_cooldown = follow_up
            .as_ref()
            .and_then(crate::action::FollowUp::recovery_ticks)
            .unwrap_or_else(|| {
                self.recovery_of(
                    player_id,
                    crate::action::ActionId::GlobalCooldown,
                    ability.id,
                )
            });
        let strike_recovery = if timed.is_some() {
            // A timed swing (#679) commits to its recovery when its active phase ends.
            0
        } else {
            self.recovery_of(
                player_id,
                crate::action::ActionId::DirectedSlash,
                ability.id,
            )
        };
        self.update_player(player_id, |player| {
            player.global_cooldown = global_cooldown;
            player.global_cooldown_total = global_cooldown;
            player.facing = facing;
            // The sword gesture supersedes a held guard (Atlas 5.2.37) and
            // commits to its recovery (#156).
            player.guard.raised = None;
            player.strike_recovery = strike_recovery;
        });
        self.pay_and_cool_down(player_id, ability);
        if let Some(follow_up) = &follow_up {
            self.spend_follow_up(player_id, follow_up);
            self.refund(player_id, follow_up.refund().min(ability.cost));
        }
        if let Some(timed) = timed {
            // The zone times the wind-up; the sweep resolves over the active ticks.
            self.begin_swing(player_id, ability.id, facing, aim, timed);
            return Ok(None);
        }
        let victim = self.strike_coverage(player_id, facing, aim)?;
        self.strike_resolves(player_id, ability.id, victim, aim, now)?;
        Ok(None)
    }

    /// A directed strike's sweep of `ability` covered `victim` (`None` a whiff):
    /// observers see the sweep, and the victim takes the weapon strike.
    pub(crate) fn strike_resolves(
        &mut self,
        player_id: PlayerId,
        ability: AbilityId,
        victim: Option<EntityRef>,
        aim: StrikeAim,
        now: u64,
    ) -> Result<(), ZoneError> {
        self.with_ability_attribution(EntityRef::Player(player_id), ability, |zone| {
            zone.resolve_strike_resolves(player_id, ability, victim, aim, now)
        })
    }

    fn resolve_strike_resolves(
        &mut self,
        player_id: PlayerId,
        ability: AbilityId,
        victim: Option<EntityRef>,
        aim: StrikeAim,
        now: u64,
    ) -> Result<(), ZoneError> {
        let source = EntityRef::Player(player_id);

        let access = self.technique_access(player_id, ability);
        let victim = victim.filter(|unit| access.permits(*unit));
        let target = victim;
        self.notify_units(
            [Some(source), target],
            crate::ZoneEvent::StrikeSwept {
                source,
                target,
                ability,
                aim,
            },
        );
        let row = crate::ability_by_id(ability);
        let effect = row.map(|ability| ability.effect);
        if let (Some(victim), Some(row), Some(effect @ AbilityEffect::WeaponStrike { .. })) =
            (victim, row, effect)
        {
            // Its combos (#1771) answer the unit it lands on.
            let payoff = self.combo_hit(player_id, row, victim, now)?;
            let amount = self.weapon_strike_amount(player_id, victim, effect);
            let amount = self.stance_damage(player_id, target, payoff.scale(amount))?;
            let before = self.struck_health(victim);
            let practice_before = self.training_hits(player_id);
            self.player_melee_hits_at(player_id, victim, amount, false, now, Some(aim.height))?;
            let taken = before.saturating_sub(self.struck_health(victim));
            self.combo_leech(player_id, row, payoff, taken);
            // The landed technique banks practice for the wielded family (#915).
            if let Some(family) = self
                .players
                .get(&player_id)
                .map(crate::melee::weapon_family)
            {
                self.practise(player_id, family, victim, before, crate::TECHNIQUE_PRACTICE);
            }
            // Only positive health damage after absorbs opens the combo (#157), on the
            // first unit a cleaving swing so struck (#909); every further unit it so
            // struck counts toward the cleave follow-up (#910). The swing cleared any
            // earlier opening as it began.
            if ability == crate::ability::ids::HEROIC_STRIKE
                && (self.struck_health(victim) < before
                    || self.training_hits(player_id) > practice_before)
            {
                self.update_player(player_id, |player| {
                    player.combo = Some(match player.combo {
                        Some(combo) => crate::ComboOpening {
                            hits: combo.hits.saturating_add(1),
                            ..combo
                        },
                        None => crate::ComboOpening {
                            target: victim,
                            elapsed: 0,
                            hits: 1,
                        },
                    });
                });
            }
        }
        Ok(())
    }

    pub(crate) fn struck_health(&self, target: EntityRef) -> u32 {
        match target {
            EntityRef::Creature(id) => self.creatures.get(&id).map_or(0, |unit| unit.health),
            EntityRef::Player(id) => self.players.get(&id).map_or(0, |unit| unit.health),
            EntityRef::Npc(_) | EntityRef::Minion(_) => 0,
        }
    }

    /// The eligible living unit a sweep from the player's body covers: nearest
    /// first, then in `EntityRef` order; `None` is a whiff.
    pub(crate) fn strike_coverage(
        &self,
        player_id: PlayerId,
        facing: u16,
        aim: StrikeAim,
    ) -> Result<Option<EntityRef>, ZoneError> {
        Ok(self
            .sweep_victims(player_id, Sweep::full(facing, aim), 0, &[], 1)?
            .first()
            .copied())
    }

    /// Up to `limit` eligible living units `sweep` covers, leaving out `excluded`:
    /// nearest first, then in `EntityRef` order (#909); empty covers nobody. With
    /// `rewind` (#680) each body is tested where it stood that many ticks ago.
    pub(crate) fn sweep_victims(
        &self,
        player_id: PlayerId,
        sweep: Sweep,
        rewind: u16,
        excluded: &[Option<EntityRef>],
        limit: usize,
    ) -> Result<Vec<EntityRef>, ZoneError> {
        let origin = self.player_position(player_id)?;
        // A rewound body may since have run up to twice its run speed out of reach.
        let margin =
            i32::from(rewind) * 2 * crate::RUN_SPEED_UNITS_PER_SECOND / i32::from(crate::TICK_HZ);
        let mut covered = Vec::new();
        for entity in self.interest.near(
            origin.x,
            origin.z,
            PLAYER_REACH_UNITS + margin + crate::hurt_volume::HURT_BROAD_UNITS,
        ) {
            if excluded.contains(&Some(entity))
                || !self.attackable_by_player(player_id, entity)
                || !self.hurt_near(entity, [origin.x, origin.z], PLAYER_REACH_UNITS + margin)
            {
                continue;
            }
            let Some(distance) = self.sweep_distance(player_id, sweep, entity, rewind)? else {
                continue;
            };
            covered.push((distance, entity));
        }
        covered.sort_unstable();
        Ok(covered
            .into_iter()
            .take(limit)
            .map(|(_, entity)| entity)
            .collect())
    }

    /// The squared XZ distance to `entity` when `sweep` from the player's body
    /// covers it: within reach, inside the arc, overlapping the height band and
    /// in line of sight. Eligibility is the caller's. With `rewind` (#680) the
    /// body is where it stood that many ticks ago, if the zone remembers it.
    pub(crate) fn sweep_distance(
        &self,
        player_id: PlayerId,
        sweep: Sweep,
        entity: EntityRef,
        rewind: u16,
    ) -> Result<Option<i64>, ZoneError> {
        let origin = self.player_position(player_id)?;
        let feet = Vec3i::new(origin.x, origin.y - PLAYER_HALF_EXTENTS_UNITS[1], origin.z);
        let body = self
            .world
            .body(crate::entity::body_id(entity))
            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?;
        let rewound = self.rewound_centre(entity, rewind);
        let centre = rewound.map_or_else(|| body.position(), |[x, y, z]| Vec3i::new(x, y, z));
        // Its volumes where it stood (#1539), in its pose now, unless the sweep cannot reach
        // its whole-body bound (#1653).
        let Some(hurt) = self
            .hurt_for_at(entity, centre, |bound| sweep.may_cover(feet, bound))
            .ok_or_else(|| ZoneError::new("creature physics body is missing"))?
        else {
            return Ok(None);
        };
        // The shared swing geometry: reach, arc (a volume on the striker is always in it) and
        // the height band above the striker's feet.
        let mut work = sim_combat::hurt::HurtWork::default();
        let covered = sweep.covers(feet, &hurt, &mut work);
        self.count_hurt(work);
        if !covered {
            return Ok(None);
        }
        let distance = xz_distance_squared([origin.x, origin.z], [centre.x, centre.z]);
        let sighted = if rewound.is_some() {
            // Present cover between the swinger and the rewound body.
            self.sight_between(
                [origin.x, origin.y, origin.z],
                [centre.x, centre.y, centre.z],
            )
        } else {
            self.line_of_sight(EntityRef::Player(player_id), entity)?
        };
        if !sighted {
            return Ok(None);
        }
        Ok(Some(distance))
    }
}

/// The horizontal arc and height band a blade covers: `half_width` either
/// side of the `centre` yaw.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Sweep {
    pub(crate) centre: u16,
    pub(crate) half_width: u16,
    pub(crate) height: StrikeHeight,
}

impl Sweep {
    /// Whether the sweep from a striker standing on `feet` covers one of `body`'s volumes
    /// (#1539): within reach, inside the arc and overlapping the height band.
    pub(crate) fn covers(
        self,
        feet: Vec3i,
        body: &sim_combat::hurt::PlacedHurt,
        work: &mut sim_combat::hurt::HurtWork,
    ) -> bool {
        body.in_swing(
            [feet.x, feet.y, feet.z],
            self.centre,
            PLAYER_REACH_UNITS,
            self.half_width,
            Some(self.height.band()),
            work,
        )
    }

    /// Whether the sweep from a striker standing on `feet` may cover a volume inside `bound`
    /// (#1653): [`Self::covers`]'s reach, arc and band against the whole body.
    pub(crate) fn may_cover(self, feet: Vec3i, bound: &sim_combat::hurt::HurtBound) -> bool {
        bound.may_be_in_swing(
            [feet.x, feet.y, feet.z],
            self.centre,
            PLAYER_REACH_UNITS,
            self.half_width,
            Some(self.height.band()),
        )
    }

    /// The whole arc of a strike aimed at `aim` from `facing`.
    pub(crate) const fn full(facing: u16, aim: StrikeAim) -> Self {
        Self {
            centre: aim.side.arc_centre(facing),
            half_width: STRIKE_ARC_HALF_WIDTH,
            height: aim.height,
        }
    }
}
