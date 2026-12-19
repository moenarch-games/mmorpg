//! The zone's own hit geometry, for a debug view (#1311): every unit's collision body and hurt
//! volumes, each basic strike's coverage while it winds up, and each creature attack's reach and
//! striking part. It reads the same state and the same functions the hit tests use
//! ([`crate::melee`]'s strike profile and `swing_coverage`, [`crate::hurt_volume`]'s placed
//! volumes and blow balls), so what a debug overlay draws is what the zone resolves. Read-only:
//! it changes nothing.
//!
//! Every attack lands on a unit's hurt volumes (#1539): its head, torso and limbs as capsules
//! that turn with its facing and follow its pose, not its collision box, which only moves it.
//! A basic strike covers a body when its weapon's slash passes within its thickness of one of
//! those volumes, aimed at that body ([`StrikeArea::slash`], `sim-combat`'s `trace`, #1315); the
//! view aims it at the nearest unit ahead, and says how far along the cut the blade is by now
//! ([`StrikeArea::swept`], #1603): nothing is struck before the contact tick, which tests the whole
//! slash, but a view can follow the blade frame by frame toward it instead of drawing the finished
//! cut from the press on. The sector ([`StrikeArea::reach`], [`StrikeArea::half_width`],
//! [`StrikeArea::band`]) only broad-phases a basic strike. A jumping strike instead covers a body with a volume
//! within [`StrikeArea::reach`] of the striker's feet (XZ), inside [`StrikeArea::half_width`]
//! either side of its facing and overlapping [`StrikeArea::band`]. Either resolves toward the
//! striker's facing at its contact tick, so the area follows the facing until then. A creature
//! begins an attack once its target's centre is within [`BiteArea::reach`] of its own (XZ), and
//! the attack lands at its contact tick if its striking part's ball ([`BiteArea::blow`], placed
//! at the attack's contact pose on the creature's body and facing then) meets one of the
//! target's volumes; a humanoid's sword slash instead.

use crate::entity::body_id;
use crate::{CreatureId, EntityRef, PlayerId, StrikeVariant, WeaponFamily, ZoneSimulation};
use sim_combat::hurt::BodyPart;

/// One hurt volume: a capsule's axis ends and radius, in units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HurtCapsule {
    pub part: BodyPart,
    pub ends: [[i32; 3]; 2],
    pub radius: i32,
}

/// One unit's collision body (an axis-aligned box about its centre, in units) and the hurt
/// volumes attacks land on (#1539).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnitBody {
    pub entity: EntityRef,
    pub centre: [i32; 3],
    pub half: [i32; 3],
    /// How much of the box its collision capsule leaves out below, above and all round (#1605,
    /// #1692): a jump's tucked legs, a roll's or a ceiling's low body, a Druid in wolf form.
    pub trim: [i32; 3],
    pub volumes: Vec<HurtCapsule>,
    /// The unit's facing, which its volumes are turned to.
    pub facing: u16,
    /// A player's hands and weapon mode as the zone holds them (#1839); `None` for other units.
    pub carried: Option<Carried>,
}

/// A player's actual main- and off-hand items and whether its weapon is drawn (#1839). Never a
/// stand-in: an empty hand is empty, even where the player then strikes as its class's family
/// ([`StrikeArea::family`]) and its drawn figure shows its class's weapon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Carried {
    pub main_hand: Option<crate::ItemId>,
    pub off_hand: Option<crate::ItemId>,
    pub weapon_drawn: bool,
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
    /// XZ distance from the feet to a volume it reaches.
    pub reach: i32,
    /// Yaw units either side of the facing.
    pub half_width: u16,
    /// Heights above the feet a volume must overlap.
    pub band: [i32; 2],
    /// Ticks to its contact; a jumping strike lands on touchdown instead.
    pub contact: u16,
    /// The weapon's slash (#1315), aimed at the nearest unit it may strike ahead: its
    /// segments and thickness; none for a jumping strike, which slams its sector. Each tick tests
    /// the frames its blade passes then (#1618): the approach, the contact frame
    /// (`sim_combat::trace::CONTACT_FRAME`) and, at the contact, the follow-through.
    pub slash: sim_combat::trace::PlacedTrace,
    /// How many of the slash's frames the blade has passed by now (#1603,
    /// `sim_combat::trace::swept_frames`): the cut followed tick by tick; 0 for a jumping strike.
    pub swept: usize,
}

/// A creature's attack winding up toward its contact, or its reach while it fights.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BiteArea {
    pub creature: CreatureId,
    pub centre: [i32; 3],
    /// Its facing.
    pub facing: u16,
    /// Half the arc of its front.
    pub half_arc: u16,
    /// The unit it attacks.
    pub target: EntityRef,
    /// XZ centre distance from which it begins an attack at its target.
    pub reach: i32,
    /// Ticks to its contact; `None` while no attack winds up.
    pub contact: Option<u16>,
    /// Where its attack strikes from if its contact were now (#1539): its striking part's ball
    /// centre and radius, the winding attack's or, between attacks, its quick one's; `None`
    /// for a humanoid, whose sword strikes.
    pub blow: Option<([i32; 3], i32)>,
}

/// The sample of a striking limb that met a body, in zone units.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CutContact {
    pub player: PlayerId,
    pub ends: [[i32; 3]; 2],
    pub radius: i32,
}

/// Everything a hitbox overlay draws.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HitboxDebug {
    pub bodies: Vec<UnitBody>,
    pub strikes: Vec<StrikeArea>,
    pub cuts: Vec<CutContact>,
    pub bites: Vec<BiteArea>,
}

impl ZoneSimulation {
    /// A unit's collision body and hurt volumes now.
    pub(crate) fn debug_body(&self, entity: EntityRef) -> Option<UnitBody> {
        let body = self.world.body(body_id(entity))?;
        let (centre, half) = (body.position(), body.half_extents());
        let volumes = self
            .hurt_of(entity)
            .map(|hurt| {
                hurt.volumes()
                    .map(|volume| HurtCapsule {
                        part: volume.part,
                        ends: volume.capsule.ends,
                        radius: volume.capsule.radius,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let player = match entity {
            EntityRef::Player(id) => self.players.get(&id),
            _ => None,
        };
        let facing = match entity {
            EntityRef::Player(_) => player.map(|player| player.facing),
            EntityRef::Creature(id) => self.creatures.get(&id).map(|creature| creature.facing),
            EntityRef::Npc(id) => self.npc_placement(id).map(|npc| npc.facing),
            EntityRef::Minion(_) => None,
        };
        Some(UnitBody {
            entity,
            centre: [centre.x, centre.y, centre.z],
            half: [half.x, half.y, half.z],
            trim: [
                i32::from(body.trim().bottom),
                i32::from(body.trim().top),
                i32::from(body.trim().side),
            ],
            volumes,
            facing: facing.unwrap_or(0),
            carried: player.map(|player| Carried {
                main_hand: player.equipment.item(crate::EquipmentSlot::MainHand),
                off_hand: player.equipment.item(crate::EquipmentSlot::OffHand),
                weapon_drawn: player.weapon_drawn,
            }),
        })
    }

    /// The zone's hit geometry now (#1311), for a debug overlay.
    #[must_use]
    pub fn hitbox_debug(&self) -> HitboxDebug {
        let mut debug = HitboxDebug::default();
        for (&player_id, player) in &self.players {
            if !player.is_alive() {
                continue;
            }
            let Some(unit) = self.debug_body(EntityRef::Player(player_id)) else {
                continue;
            };
            if let Some(strike) = player
                .melee
                .pending
                .and_then(|pending| self.strike_area(player_id, pending))
            {
                debug.strikes.push(strike);
            }
            // A timed directed swing's blade too (#1817): stick figures and the overlay follow it.
            if let Some(strike) = player
                .swing
                .and_then(|swing| self.swing_area(player_id, swing))
            {
                debug.strikes.push(strike);
            }
            debug.bodies.push(unit);
        }
        for (&creature_id, creature) in &self.creatures {
            if !creature.is_alive() {
                continue;
            }
            let Some(unit) = self.debug_body(EntityRef::Creature(creature_id)) else {
                continue;
            };
            let centre = unit.centre;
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
            let heavy = creature
                .attack
                .is_some_and(|pending| pending.attack == crate::CreatureAttack::Heavy);
            debug.bites.push(BiteArea {
                creature: creature_id,
                centre,
                facing: creature.facing,
                half_arc: crate::BITE_HALF_ARC,
                target,
                reach: crate::ai::creature_reach(template, target),
                contact: creature.attack.map(|pending| pending.contact),
                blow: self.creature_blow_ball(creature_id, heavy),
            });
        }
        for npc in self.content.npcs() {
            if !self.npc_hidden(npc.id)
                && let Some(unit) = self.debug_body(EntityRef::Npc(npc.id))
            {
                debug.bodies.push(unit);
            }
        }
        for &minion_id in self.minions.keys() {
            if let Some(unit) = self.debug_body(EntityRef::Minion(minion_id)) {
                debug.bodies.push(unit);
            }
        }
        debug
    }

    /// Player `player_id`'s timed directed swing as it stands now (#1817): the measured slash its
    /// blade strikes with ([`crate::DIRECTED_FRAMES`]) at the clip's own height, and how far along
    /// it the blade is; the sector's fields describe the aim's parry arc.
    fn swing_area(&self, player_id: PlayerId, swing: crate::Swing) -> Option<StrikeArea> {
        let [x, y, z] = self.player_feet(player_id).ok()?;
        let feet = sim_foundation::physics::Vec3i::new(x, y, z);
        let trace = sim_combat::melee::directed_trace(crate::strike_cell(swing.aim));
        let frames = trace.segments.len().min(crate::DIRECTED_FRAMES);
        let trace = sim_combat::trace::StrikeTrace {
            segments: &trace.segments[..frames],
            ..trace
        };
        let slash = sim_combat::trace::place(
            feet,
            swing.facing,
            &trace,
            crate::DIRECTED_PITCH,
            sim_combat::trace::TraceScale::ONE,
        );
        let swept = if swing.elapsed <= swing.startup {
            0
        } else {
            usize::from(swing.slice(swing.elapsed - swing.startup - 1).frames[1])
        };
        let contact =
            crate::swing_contact_ticks(swing.startup, swing.active).saturating_sub(swing.elapsed);
        Some(StrikeArea {
            player: player_id,
            family: crate::WeaponFamily::Sword,
            variant: StrikeVariant::First,
            feet: [x, y, z],
            facing: swing.facing,
            reach: crate::unit::PLAYER_REACH_UNITS,
            half_width: crate::STRIKE_ARC_HALF_WIDTH,
            band: swing.aim.height.band(),
            contact,
            slash,
            swept,
        })
    }

    /// Player `player_id`'s strike `pending` as it stands now: its sector, its slash and how far
    /// along the cut the blade is.
    pub(crate) fn strike_area(
        &self,
        player_id: PlayerId,
        pending: crate::PendingStrike,
    ) -> Option<StrikeArea> {
        let player = self.players.get(&player_id)?;
        let centre = self
            .world
            .body(body_id(EntityRef::Player(player_id)))?
            .position();
        let profile = crate::melee::strike_profile_of(player, pending.family, pending.variant);
        let row = crate::FamilyMelee::of(pending.family);
        let (slash, swept) = if pending.variant == StrikeVariant::Jumping {
            (sim_combat::trace::PlacedTrace::default(), 0)
        } else {
            (
                self.debug_balls(player_id, player.facing, pending, profile),
                sim_combat::trace::swept_frames(pending.contact),
            )
        };
        Some(StrikeArea {
            player: player_id,
            family: pending.family,
            variant: pending.variant,
            feet: [
                centre.x,
                centre.y - crate::PLAYER_HALF_EXTENTS_UNITS[1],
                centre.z,
            ],
            facing: player.facing,
            reach: profile.reach_units,
            half_width: profile.half_width,
            band: row.band,
            contact: pending.contact,
            slash,
            swept,
        })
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
            self.trace_candidates(player_id, feet, profile, &[], |_| true)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(_, body)| Some((body.aim_point()?, body.span())))
                .filter(|(centre, _)| {
                    sim_combat::swing::within_arc(
                        [centre[0] - feet.x, centre[2] - feet.z],
                        facing,
                        crate::trig::YAW_QUARTER_TURN,
                    )
                })
                .min_by_key(|(centre, _)| {
                    crate::trig::xz_length(centre[0] - feet.x, centre[2] - feet.z)
                })
                .map_or(0, |(_, [low, high])| {
                    sim_combat::trace::aim_pitch(&trace, low - feet.y, high - feet.y)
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
