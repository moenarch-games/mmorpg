//! The zone's own hit geometry, for a debug view (#1311): every unit's collision body, each
//! basic strike's coverage while it winds up, and each creature attack's reach. It reads the
//! same state and the same functions the hit tests use ([`crate::melee`]'s strike profile and
//! `swing_coverage`, the creature reach of [`crate::creature_attack::attack_reach`]), so what a
//! debug overlay draws is what the zone resolves. Read-only: it changes nothing.
//!
//! A basic strike covers a body its weapon's slash passes within its thickness of, aimed at that
//! body ([`StrikeArea::slash`], `sim-combat`'s `trace`, #1315); the view aims it at the nearest
//! unit ahead. A jumping strike instead covers a body whose centre lies within
//! [`StrikeArea::reach`] of the striker's feet (XZ), inside [`StrikeArea::half_width`] either
//! side of its facing and overlapping [`StrikeArea::band`] (`swing_covers`). Either resolves
//! toward the striker's facing at its contact tick, so the area follows the facing until then.
//! A creature's attack lands on the unit it began on if that unit's centre is within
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
#[derive(Clone, Debug, Eq, PartialEq)]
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
    /// The weapon's slash (#1315), aimed at the nearest unit it may strike ahead: its
    /// segments and thickness; none for a jumping strike, which slams its sector.
    pub slash: sim_combat::trace::PlacedTrace,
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
                let slash = if pending.variant == StrikeVariant::Jumping {
                    sim_combat::trace::PlacedTrace::default()
                } else {
                    self.debug_balls(player_id, player.facing, pending, profile)
                };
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
                    slash,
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

    /// A winding strike's slash at its camera aim (#1319), or without one aimed at the nearest
    /// unit it may strike in front of it.
    fn debug_balls(
        &self,
        player_id: PlayerId,
        facing: u16,
        pending: crate::PendingStrike,
        profile: crate::StrikeProfile,
    ) -> sim_combat::trace::PlacedTrace {
        let Ok(at) = self.player_feet(player_id) else {
            return Default::default();
        };
        self.strike_descriptor(player_id, facing, pending, profile)
            .slash(at, facing)
    }

    pub(crate) fn strike_descriptor(
        &self,
        player_id: PlayerId,
        facing: u16,
        pending: crate::PendingStrike,
        profile: crate::StrikeProfile,
    ) -> crate::training::TrainingStrike {
        let (family, variant) = (pending.family, pending.variant);
        let item = self.main_hand(player_id);
        let (_, trace) = crate::strike_geometry(family, variant, crate::WeaponLook::of_item(item));
        let [x, y, z] = self.player_feet(player_id).unwrap_or_default();
        let feet = sim_foundation::physics::Vec3i::new(x, y, z);
        let pitch = pending.aim.unwrap_or_else(|| {
            self.trace_candidates(player_id, feet, profile)
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, centre, _)| {
                    sim_combat::swing::within_arc(
                        [centre.x - feet.x, centre.z - feet.z],
                        facing,
                        crate::trig::YAW_QUARTER_TURN,
                    )
                })
                .min_by_key(|(_, centre, _)| {
                    crate::trig::xz_length(centre.x - feet.x, centre.z - feet.z)
                })
                .map_or(0, |(_, centre, half)| {
                    sim_combat::trace::aim_pitch(
                        &trace,
                        centre.y - half.y - feet.y,
                        centre.y + half.y - feet.y,
                    )
                })
        });
        let scale = crate::combat::trace_scale(family, variant, item, profile);
        crate::training::TrainingStrike {
            family: family.code(),
            variant: variant.code(),
            item: item.map_or(0, crate::ItemId::get),
            pitch,
            reach: u16::try_from(profile.reach_units).unwrap_or(u16::MAX),
            half_width: profile.half_width,
            stretch: u16::try_from(scale.reach_permille).unwrap_or(u16::MAX),
            thickness: u16::try_from(scale.radius_permille).unwrap_or(u16::MAX),
        }
    }
}
