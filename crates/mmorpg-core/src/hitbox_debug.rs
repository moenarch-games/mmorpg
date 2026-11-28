//! The zone's own hit geometry, for a debug view (#1311): every unit's collision body, each
//! basic strike's coverage while it winds up, and each creature attack's reach. It reads the
//! same state and the same functions the hit tests use ([`crate::melee`]'s strike profile and
//! `swing_coverage`, the creature reach of [`crate::creature_attack::attack_reach`]), so what a
//! debug overlay draws is what the zone resolves. Read-only: it changes nothing.
//!
//! A strike covers a body whose centre lies within [`StrikeArea::reach`] of the striker's feet
//! (XZ) and inside [`StrikeArea::half_width`] either side of its facing, and whose vertical
//! extent overlaps [`StrikeArea::band`] above the feet (`sim-combat`'s `swing_covers`). It
//! resolves toward the striker's facing at its contact tick, so the area follows the facing
//! until then. A creature's attack lands on the unit it began on if that unit's centre is within
//! [`BiteArea::reach`] of the creature's centre (XZ) at the contact tick, and, for a flier,
//! within its bite height, and in front of it ([`crate::BITE_HALF_ARC`] of its facing, #1313).

use crate::entity::body_id;
use crate::{CreatureId, EntityRef, PlayerId, StrikeVariant, WeaponFamily, ZoneSimulation};

/// One unit's collision body: an axis-aligned box about its centre, in units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitBody {
    pub entity: EntityRef,
    pub centre: [i32; 3],
    pub half: [i32; 3],
}

/// A player's basic strike winding up toward its contact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StrikeArea {
    pub player: PlayerId,
    pub family: WeaponFamily,
    pub variant: StrikeVariant,
    /// The striker's feet, the sector's apex.
    pub feet: [i32; 3],
    /// The facing it resolves toward if the contact were now.
    pub facing: u16,
    /// XZ centre distance it reaches.
    pub reach: i32,
    /// Yaw units either side of the facing.
    pub half_width: u16,
    /// Heights above the feet a body must overlap.
    pub band: [i32; 2],
    /// Ticks to its contact; a jumping strike lands on touchdown instead.
    pub contact: u16,
}

/// A creature's attack winding up toward its contact, or its reach while it fights.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BiteArea {
    pub creature: CreatureId,
    pub centre: [i32; 3],
    /// Its facing; it bites only within [`crate::BITE_HALF_ARC`] of it.
    pub facing: u16,
    /// Half the arc it bites in.
    pub half_arc: u16,
    /// The unit it attacks.
    pub target: EntityRef,
    /// XZ centre distance at which it reaches its target at the contact tick: its reach plus the
    /// step of slack a winding blow allows.
    pub reach: i32,
    /// Ticks to its contact; `None` while no attack winds up.
    pub contact: Option<u16>,
}

/// Everything a hitbox overlay draws.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HitboxDebug {
    pub bodies: Vec<UnitBody>,
    pub strikes: Vec<StrikeArea>,
    pub bites: Vec<BiteArea>,
}

impl ZoneSimulation {
    /// The zone's hit geometry now (#1311), for a debug overlay.
    #[must_use]
    pub fn hitbox_debug(&self) -> HitboxDebug {
        let mut debug = HitboxDebug::default();
        let body = |entity: EntityRef| {
            self.world.body(body_id(entity)).map(|body| {
                let (centre, half) = (body.position(), body.half_extents());
                UnitBody {
                    entity,
                    centre: [centre.x, centre.y, centre.z],
                    half: [half.x, half.y, half.z],
                }
            })
        };
        for (&player_id, player) in &self.players {
            if !player.is_alive() {
                continue;
            }
            let Some(unit) = body(EntityRef::Player(player_id)) else {
                continue;
            };
            debug.bodies.push(unit);
            if let Some(pending) = player.melee.pending {
                let profile =
                    crate::melee::strike_profile_of(player, pending.family, pending.variant);
                let row = crate::FamilyMelee::of(pending.family);
                debug.strikes.push(StrikeArea {
                    player: player_id,
                    family: pending.family,
                    variant: pending.variant,
                    feet: [
                        unit.centre[0],
                        unit.centre[1] - crate::PLAYER_HALF_EXTENTS_UNITS[1],
                        unit.centre[2],
                    ],
                    facing: player.facing,
                    reach: profile.reach_units,
                    half_width: profile.half_width,
                    band: row.band,
                    contact: pending.contact,
                });
            }
        }
        for (&creature_id, creature) in &self.creatures {
            if !creature.is_alive() {
                continue;
            }
            let Some(unit) = body(EntityRef::Creature(creature_id)) else {
                continue;
            };
            debug.bodies.push(unit);
            let Ok((_, template)) = Self::creature_content(&self.content, creature_id) else {
                continue;
            };
            let target = creature
                .attack
                .map(|pending| pending.target)
                .or_else(|| creature.top_threat());
            let Some(target) = target else {
                continue;
            };
            let slack = if creature.attack.is_some() {
                crate::CREATURE_ATTACK_SLACK_UNITS
            } else {
                0
            };
            debug.bites.push(BiteArea {
                creature: creature_id,
                centre: unit.centre,
                facing: creature.facing,
                half_arc: crate::BITE_HALF_ARC,
                target,
                reach: crate::ai::creature_reach(template.family, target) + slack,
                contact: creature.attack.map(|pending| pending.contact),
            });
        }
        debug
    }
}
