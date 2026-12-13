//! What a bot sees: everything it reads of the zone, in this one place.
//!
//! A bot reads what the zone shows the player it plays, and nothing else: that player's own
//! projection (the units round it with where they are, how they move and whether they live, its
//! own health, and this tick's events, which carry a creature's attack as it begins) and the
//! fresh rules' read-only views of the zone's one adapter (its own bar and slots, what a
//! fighter's body shows of its move, the statuses on a unit). It never reads a fighter's state
//! and never changes the zone.

use mmorpg_core::{
    AbilityId, AuraKind, EntityKind, EntityRef, FightAim, FightKit, FightTell, FightView,
    PLAYER_HALF_EXTENTS_UNITS, PlayerId, SheetStamps, ZoneEvent, ZoneSimulation,
};

/// Zone units in a metre.
const UNITS: f32 = 100.0;
/// Ticks in a second.
pub(crate) const HZ: f32 = mmorpg_core::TICK_HZ as f32;

/// The bot's own fighter.
pub(crate) struct Own {
    /// The body's centre, in metres.
    pub at: [f32; 3],
    /// Where the body faces, in radians (0 faces +Z, a quarter turn faces +X).
    pub facing: f32,
    pub health: u32,
    pub max_health: u32,
    pub tell: FightTell,
    pub fight: FightView,
    pub kit: &'static FightKit,
}

/// A living unit the bot may attack.
#[derive(Clone, Copy)]
pub(crate) struct Unit {
    pub unit: EntityRef,
    /// The body's centre, in metres.
    pub at: [f32; 3],
    /// Its speed over the ground, in metres a second (X, Z).
    pub velocity: [f32; 2],
    /// The body's radius and height, in metres.
    pub radius: f32,
    pub height: f32,
    /// What a fresh fighter's body shows; `None` for a creature.
    pub tell: Option<FightTell>,
}

/// An attack a creature was seen beginning this tick.
#[derive(Clone, Copy)]
pub(crate) struct Began {
    pub source: EntityRef,
    /// Ticks until it lands.
    pub lands_in: u16,
    /// The ability a creature casts, when it is one.
    pub ability: Option<AbilityId>,
}

/// One tick as the bot's player sees it.
pub(crate) struct View {
    pub tick: u64,
    pub own: Own,
    /// Nearest first.
    pub hostile: Vec<Unit>,
    pub began: Vec<Began>,
}

/// A status on a unit: its kind, the ability that put it there and the seconds it has left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Status {
    pub kind: AuraKind,
    pub ability: AbilityId,
    pub left: f32,
}

/// The bot's eyes: the sheets its projection already held, so they are not built every tick.
#[derive(Default)]
pub(crate) struct Sight {
    held: SheetStamps,
}

fn metres(units: [i32; 3]) -> [f32; 3] {
    #[allow(clippy::cast_precision_loss)]
    units.map(|axis| axis as f32 / UNITS)
}

/// A yaw of the zone (65 536 to the turn) in radians.
pub(crate) fn radians(yaw: u16) -> f32 {
    f32::from(yaw) * (core::f32::consts::TAU / 65_536.0)
}

/// An angle in radians as a yaw of the zone.
pub(crate) fn yaw(radians: f32) -> u16 {
    let turns = radians / core::f32::consts::TAU;
    let wrapped = turns - libm::floorf(turns);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let units = libm::roundf(wrapped * 65_536.0) as u32;
    (units % 65_536) as u16
}

impl Sight {
    /// What `me` sees before the coming tick; `None` when it is not a living fighter of a zone
    /// that plays by the fresh rules, or its hands hold nothing it can fight with (#1908): a
    /// fighter without moves has nothing to decide.
    pub(crate) fn read(&mut self, zone: &ZoneSimulation, me: PlayerId) -> Option<View> {
        let tell = zone.fight_tell(me)?;
        let fight = zone.fight_view(me)?;
        tell.arms.weapon?;
        let kit = mmorpg_core::fight_rules().kit(tell.arms, tell.class);
        let projection = zone.project_for_publish(me, &self.held).ok()?;
        self.held = projection.sheets;
        let snapshot = projection.snapshot;
        if snapshot.viewer.dead {
            return None;
        }
        let own = snapshot
            .entities
            .iter()
            .find(|unit| unit.entity() == EntityRef::Player(me))?;
        let own = Own {
            at: metres(own.position),
            facing: radians(own.facing),
            health: snapshot.viewer.health,
            max_health: snapshot.viewer.max_health,
            tell,
            fight,
            kit,
        };
        let templates = zone.content().creature_templates();
        let mut hostile: Vec<Unit> = snapshot
            .entities
            .iter()
            .filter(|unit| {
                unit.flags.attackable
                    && !unit.flags.dead
                    && matches!(unit.kind, EntityKind::Player | EntityKind::Creature)
            })
            .map(|unit| {
                let half = match unit.kind {
                    EntityKind::Creature => templates
                        .iter()
                        .find(|template| template.id.get() == unit.appearance)
                        .map_or(PLAYER_HALF_EXTENTS_UNITS, |template| template.half_extents),
                    _ => PLAYER_HALF_EXTENTS_UNITS,
                };
                let half = metres(half);
                Unit {
                    unit: unit.entity(),
                    at: metres(unit.position),
                    // The projection's velocity is in units a tick.
                    velocity: [unit.velocity[0], unit.velocity[2]]
                        .map(|axis| f32::from(axis) * HZ / UNITS),
                    radius: half[0].max(half[2]),
                    height: 2.0 * half[1],
                    tell: match unit.entity() {
                        EntityRef::Player(id) => zone.fight_tell(id),
                        _ => None,
                    },
                }
            })
            .collect();
        let flat = |unit: &Unit| libm::hypotf(unit.at[0] - own.at[0], unit.at[2] - own.at[2]);
        hostile.sort_by(|a, b| flat(a).total_cmp(&flat(b)).then(a.unit.cmp(&b.unit)));
        let began = snapshot
            .events
            .iter()
            .filter_map(|event| match *event {
                ZoneEvent::CreatureAttackBegan {
                    source, contact, ..
                } => Some(Began {
                    source,
                    lands_in: contact,
                    ability: None,
                }),
                ZoneEvent::SwingBegan {
                    source: source @ EntityRef::Creature(_),
                    startup,
                    ..
                } => Some(Began {
                    source,
                    lands_in: u16::from(startup),
                    ability: None,
                }),
                ZoneEvent::CastStarted {
                    source: source @ EntityRef::Creature(_),
                    ability,
                    ticks,
                    ..
                } => Some(Began {
                    source,
                    lands_in: ticks,
                    ability: Some(ability),
                }),
                _ => None,
            })
            .collect();
        Some(View {
            tick: snapshot.tick,
            own,
            hostile,
            began,
        })
    }

    /// The statuses on `unit`, as a fighter beside it sees them.
    pub(crate) fn statuses(zone: &ZoneSimulation, unit: EntityRef) -> Vec<Status> {
        zone.fight_statuses(unit)
            .into_iter()
            .map(|aura| Status {
                kind: aura.kind,
                ability: aura.ability,
                left: f32::from(aura.remaining) / HZ,
            })
            .collect()
    }

    /// The aim a client's centred reticle sends for a look from the body's centre at `from`
    /// toward `toward` (metres): the zone's own client aid.
    pub(crate) fn reticle(
        zone: &ZoneSimulation,
        me: PlayerId,
        from: [f32; 3],
        toward: [f32; 3],
    ) -> Option<FightAim> {
        zone.fight_reticle(
            me,
            from.map(|axis| axis * UNITS),
            toward.map(|axis| axis * UNITS),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yaw_survives_the_way_to_radians_and_back() {
        for units in [0_u16, 1, 16_384, 32_768, 49_152, 65_535] {
            assert_eq!(yaw(radians(units)), units);
        }
        assert_eq!(yaw(-core::f32::consts::FRAC_PI_2), 49_152);
        assert_eq!(yaw(core::f32::consts::TAU), 0);
    }
}
