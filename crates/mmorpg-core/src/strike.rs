//! Directed strikes (#154): the Warden's pointer-aimed execution mode of
//! Heroic Strike. The client submits facing and a high/middle/low,
//! left/centre/right aim; the zone resolves which eligible unit the sword's
//! physical sweep covers (Atlas 5.2.27, 5.2.53).
//!
//! **Coverage** is the blade (#1802, Atlas 5.2.i1802): the strike table names the clip each aim
//! plays ([`directed_row`]: up an overhead, sideways a forehand or backhand, the centre a
//! thrust or a low sweep), and the zone traces the slash measured from that clip
//! ([`sim_combat::melee::directed_trace`]) exactly as a basic strike's (#1315): turned to the
//! strike facing at the clip's own height (the aim's height is the cut: a high overhead passes over
//! a wolf a low sweep meets), a body covered when the blade passes within
//! its thickness of one of its volumes. Static content colliders still block it through the
//! physics world ray query that line of sight uses. The aim's height still names the lane a
//! shield guard meets (#156).
//!
//! Every covered living unit, nearest first (ties in `EntityRef` order), takes the ability's
//! weapon-strike damage, up to the row's cleave: the blade carves through every body on its
//! arc. A timed swing (#679), as in Greyhaven, sweeps the same slash over its active ticks and
//! strikes what each tick's share covers, up to the same cleave (#909). A sweep that covers
//! nobody still swings: it pays the shared Rage cost and starts the shared
//! global cooldown like the selected-target mode (one ability, Atlas 5.2.53),
//! and reports a whiff.
//!
//! [`STRIKE_ARC_HALF_WIDTH`] and [`STRIKE_SIDE_OFFSET`] remain only for a timed swing's
//! projectile parry, which still tests the side's arc and lane.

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
        // The blade carves through every body it covers, up to its row's cleave (#1802).
        let victims = self.strike_coverage(player_id, facing, aim)?;
        if victims.is_empty() {
            self.strike_resolves(player_id, ability.id, None, aim, now)?;
        }
        for victim in victims {
            self.pending_contact =
                self.directed_contact(player_id, victim, Sweep::full(facing, aim), 0);
            self.strike_resolves(player_id, ability.id, Some(victim), aim, now)?;
            self.pending_contact = None;
        }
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
            // The body reacts as the strike table's row says, along the cut (#1802), and the blow
            // announces where it landed (#1817).
            if taken > 0 || self.training_hits(player_id) > practice_before {
                if let Some(contact) = self
                    .pending_contact
                    .take()
                    .filter(|contact| contact.target == victim)
                {
                    self.announce_contact(contact);
                }
                let facing = self
                    .players
                    .get(&player_id)
                    .map_or(0, |player| player.facing);
                self.cleave_reaction(player_id, victim, directed_row(aim), facing);
            }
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

    /// Where `sweep`'s blade meets `victim` (#1817), as its hit test placed the body `rewind`
    /// ticks back.
    pub(crate) fn directed_contact(
        &self,
        player_id: PlayerId,
        victim: EntityRef,
        sweep: Sweep,
        rewind: u16,
    ) -> Option<crate::cleave::PendingContact> {
        let trace = crate::combat::BasicTrace::directed(sweep.aim);
        self.blade_contact(
            player_id,
            victim,
            (&trace, sweep.facing, Some(DIRECTED_PITCH)),
            usize::from(sweep.frames[0])..usize::from(sweep.frames[1]),
            rewind,
        )
    }

    pub(crate) fn struck_health(&self, target: EntityRef) -> u32 {
        match target {
            EntityRef::Creature(id) => self.creatures.get(&id).map_or(0, |unit| unit.health),
            EntityRef::Player(id) => self.players.get(&id).map_or(0, |unit| unit.health),
            EntityRef::Npc(_) | EntityRef::Minion(_) => 0,
        }
    }

    /// The eligible living units a directed strike's whole slash from the player's body covers,
    /// up to its row's cleave (#1802): nearest first, then in `EntityRef` order; empty is a whiff.
    pub(crate) fn strike_coverage(
        &self,
        player_id: PlayerId,
        facing: u16,
        aim: StrikeAim,
    ) -> Result<Vec<EntityRef>, ZoneError> {
        self.sweep_victims(
            player_id,
            Sweep::full(facing, aim),
            0,
            &[],
            usize::from(directed_row(aim).cleave),
        )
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

/// A directed slash sweeps at its clip's own height, never bent toward a body (#1802, Atlas
/// 5.2.27): the aim's height is the cut, so a high overhead passes over a wolf a low sweep meets.
pub const DIRECTED_PITCH: i16 = 0;

/// The frames of its measured slash a directed strike hits with (#1802): the approach, the contact
/// frame and the first tick of its follow-through. The second follow-through tick, where an
/// overhead or a high diagonal sinks past its target toward the ground, is drawn but strikes
/// nothing: the aim's height is the cut (Atlas 5.2.27), so a high cut never reaches a wolf on
/// its way down.
pub const DIRECTED_FRAMES: usize =
    sim_combat::trace::CONTACT_FRAME + 1 + sim_combat::trace::FRAMES_PER_TICK as usize;

/// The strike table's cell of `aim` (#1802).
#[must_use]
pub const fn strike_cell(aim: StrikeAim) -> sim_combat::melee::Cell {
    sim_combat::melee::Cell {
        height: aim.height.code(),
        side: aim.side.code(),
    }
}

/// The strike table's row of the directed strike toward `aim` (#1802).
#[must_use]
pub const fn directed_row(aim: StrikeAim) -> sim_combat::melee::StrikeRow {
    sim_combat::melee::sword_strike(sim_combat::melee::StrikeId::Directed(strike_cell(aim)))
}

/// The blade a directed strike sweeps (#1802): the slash measured from the clip the strike
/// table names for its aim ([`sim_combat::melee::directed_trace`]), turned to the strike's
/// facing, at the clip's own height ([`DIRECTED_PITCH`]), over `frames` of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Sweep {
    pub(crate) facing: u16,
    pub(crate) aim: StrikeAim,
    /// The slash frames it tests, `[from, to)`.
    pub(crate) frames: [u8; 2],
}

impl Sweep {
    fn frames(self) -> std::ops::Range<usize> {
        usize::from(self.frames[0])..usize::from(self.frames[1])
    }

    /// Whether the slash from a striker standing on `feet` passes within its thickness of one
    /// of `body`'s volumes (#1539).
    pub(crate) fn covers(
        self,
        feet: Vec3i,
        body: &sim_combat::hurt::PlacedHurt,
        work: &mut sim_combat::hurt::HurtWork,
    ) -> bool {
        crate::combat::BasicTrace::directed(self.aim).covers_frames(
            feet,
            self.facing,
            Some(DIRECTED_PITCH),
            body,
            self.frames(),
            work,
        )
    }

    /// Whether the slash from a striker standing on `feet` may cover a volume inside `bound`
    /// (#1653): the bound of its frames at every pitch against the whole body.
    pub(crate) fn may_cover(self, feet: Vec3i, bound: &sim_combat::hurt::HurtBound) -> bool {
        crate::combat::BasicTrace::directed(self.aim)
            .bound(self.frames(), Some(DIRECTED_PITCH))
            .is_some_and(|slash| slash.may_touch(feet, self.facing, bound))
    }

    /// The whole slash of a strike aimed at `aim` from `facing`.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) const fn full(facing: u16, aim: StrikeAim) -> Self {
        Self {
            facing,
            aim,
            frames: [0, DIRECTED_FRAMES as u8],
        }
    }

    /// The horizontal arc and height band a projectile parry (#679) still tests: the side's
    /// arc and the aim's lane, not the blade.
    pub(crate) const fn parry_arc(self) -> (u16, u16, [i32; 2]) {
        (
            self.aim.side.arc_centre(self.facing),
            STRIKE_ARC_HALF_WIDTH,
            self.aim.height.band(),
        )
    }
}
