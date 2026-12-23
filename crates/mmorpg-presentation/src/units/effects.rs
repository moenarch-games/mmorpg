//! Spell visuals and actor actions, observed from authoritative projections.
//!
//! An effect starts from a projection event (or from the viewer's own cast, aura or guard
//! state), lives for a fixed time or while its cast, aura or guard lasts, and expires on its own.
//! Every visible actor (except NPCs) plays its own attempts: swings, casts that hold while they
//! run, and releases. Death and interrupts end an action. Nothing here feeds back into the zone.
use super::{
    animation::{Action, Stance},
    kit::*,
    kit_effects::{Instance, KitEffects},
};
use crate::{Draw, colour::rgb, geometry::V};
use mmorpg_core::{
    AbilityEffect, AbilityId, AbilityUser, AuraKind, CreatureAttack, CreatureFamily, EntityRef,
    PlayerClass, StrikeAim, StrikeHeight, TICK_HZ, ZoneEvent, ZoneSnapshot,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::{PI, TAU},
};

#[derive(Clone, Copy, PartialEq)]
enum Visual {
    Projectile,
    Ring,
    Bubble,
    Shards,
    Swing,
    /// Frost Breath (#292): a spray fanning out along the caster's facing.
    Cone,
    /// Lightning Beam (#292): held along the caster's facing while it channels.
    Beam,
    /// Two units struck each other at once (#1912): a flash between them.
    MutualImpact,
    /// Chain Lightning (#292): arcs from the caster through each victim in turn.
    Chain,
    /// A lasting condition the zone put on the target (#956), held exactly while its aura
    /// does: it wanes over the aura's life and plays its end once the zone lifts it.
    Condition(Condition),
    /// The unit the viewer's companion or minions fight (#934): marks round its feet while
    /// their swings land on it.
    Quarry,
    /// The viewer's companion or minion is being hit (#934): a red pulse at its feet.
    Threatened,
    /// Drain Life (#301): a tether from the target back to the caster while it channels.
    Drain,
    /// A creature special's danger footprint (#276, #1770, Atlas 6.6.29–6.6.31): the area its
    /// catalog effect strikes, filling over the zone's wind-up, then a brief burst when it
    /// resolves.
    Danger {
        footprint: Footprint,
        burst: bool,
    },
    /// A beast began an attack (#1770): a flash on it, larger and longer for a heavy attack or
    /// a long wind-up, so a strike reads about a second ahead.
    WindUp {
        strong: bool,
    },
    /// A beast whose charge or heavy attack missed the viewer stands winded (#1770): stars
    /// circle its head while the zone's punish window lasts.
    Winded,
    Impact {
        critical: bool,
    },
    Sweep {
        aim: StrikeAim,
        hit: bool,
    },
    /// Where a sword blow landed on its target (#1817): a flash, sparks along the cut and a short
    /// streak at the point the zone announced, on the struck volume.
    Contact {
        landed: super::combat_marks::Landed,
    },
    /// A player's basic strike (#885) winding up to its contact `contact` seconds after it began: its
    /// trail is the measured slash the zone traces (#1802), aimed at the camera's `aim` or level.
    Slash {
        family: mmorpg_core::WeaponFamily,
        variant: mmorpg_core::StrikeVariant,
        contact: f64,
        aim: Option<i16>,
    },
    /// The viewer's raised shield: its lane and whether it protects, waits or is broken.
    Guard {
        lane: StrikeHeight,
        state: GuardState,
    },
    /// A blow met a guard in `lane`: blocked, or overpowering it. The source is the defender.
    Block {
        lane: StrikeHeight,
        broken: bool,
    },
    /// A strike's timing reward at the striker's feet (#928): a timed landing's dust burst, or
    /// a pulse held while the follow-up window is open.
    Reward {
        follow_up: bool,
    },
}

/// A lasting hostile condition drawn on the unit it holds (#956). Only an aura the zone
/// reports applied starts one, so a miss, evade or resist shows nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// The Necromancer's damage over time: a dark wisp rising off the victim.
    Corruption,
    /// The Rogue's damage over time: green droplets falling into a sickly pool.
    Poison,
    /// A root that binds (Entangling Roots, #304): vines coil round the feet.
    Roots,
    /// A nova's root (Frost Nova, #933): ice locks the feet.
    Frost,
}

impl Condition {
    /// The condition the aura of `ability` shows, from its catalog effect and class, not its ID.
    #[must_use]
    pub fn of(ability: AbilityId) -> Option<Self> {
        let ability = mmorpg_core::ability_by_id(ability)?;
        let class = match ability.user {
            AbilityUser::Class(class) => Some(class),
            AbilityUser::Creature | AbilityUser::Status | AbilityUser::Fight => None,
        };
        match (ability.aura()?.kind, ability.effect, class) {
            (AuraKind::DamageOverTime, _, Some(PlayerClass::Necromancer)) => Some(Self::Corruption),
            (AuraKind::DamageOverTime, _, Some(PlayerClass::Rogue)) => Some(Self::Poison),
            (AuraKind::Root, AbilityEffect::Nova { .. }, _) => Some(Self::Frost),
            (AuraKind::Root, _, _) => Some(Self::Roots),
            _ => None,
        }
    }

    /// Whether it holds the unit's feet: a held humanoid struggles against it.
    #[must_use]
    pub const fn roots(self) -> bool {
        matches!(self, Self::Roots | Self::Frost)
    }
}

/// The ground a creature special strikes (#1770), metres, from its catalog effect: a ring round
/// the caster (Stomp, Redbrand Whirl, Reaver's Sweep, Last Command) or an arc ahead of it along
/// its facing (Overhead Smash). A body any of whose volumes lies inside is caught (#1539), so
/// the footprint is the ground to get clear of, whole.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Footprint {
    Ring { radius: f64 },
    Arc { range: f64, half_angle: f64 },
}

impl Footprint {
    /// The footprint of creature special `id`, if its effect strikes a fixed area.
    fn of(id: u32) -> Option<Self> {
        let ability = mmorpg_core::ability_by_id(AbilityId::new(id))?;
        if !matches!(ability.user, AbilityUser::Creature) {
            return None;
        }
        match ability.effect {
            AbilityEffect::Stomp { radius, .. } => Some(Self::Ring {
                radius: f64::from(radius) / 100.,
            }),
            AbilityEffect::Smash {
                range, half_angle, ..
            } => Some(Self::Arc {
                range: f64::from(range) / 100.,
                half_angle: f64::from(half_angle).to_radians(),
            }),
            _ => None,
        }
    }

    /// Points along its edge, about every `step` metres, for a source standing at `feet` facing
    /// `yaw`, each with the yaw of the edge there; at `scale` of its size.
    fn edge(self, feet: V, yaw: f64, scale: f64, step: f64) -> Vec<(V, f64)> {
        let at = |a: f64, d: f64| [feet[0] + a.sin() * d, feet[1], feet[2] + a.cos() * d];
        let arc = |from: f64, to: f64, d: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a footprint's edge is a few dozen steps"
            )]
            let n = ((to - from) * d / step).ceil().max(1.) as usize;
            (0..=n)
                .map(|i| {
                    let a = from + (to - from) * i as f64 / n as f64;
                    (at(a, d), a + PI / 2.)
                })
                .collect::<Vec<_>>()
        };
        match self {
            Self::Ring { radius } => {
                let mut points = arc(0., TAU, radius * scale);
                points.pop();
                points
            }
            Self::Arc { range, half_angle } => {
                let reach = range * scale;
                let mut points = arc(yaw - half_angle, yaw + half_angle, reach);
                // Its two straight sides, from the caster out to the arc.
                for side in [yaw - half_angle, yaw + half_angle] {
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a footprint's side is a few steps"
                    )]
                    let n = (reach / step).ceil().max(1.) as usize;
                    points.extend((1..n).map(|i| (at(side, reach * i as f64 / n as f64), side)));
                }
                points
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum GuardState {
    Protecting,
    Suspended,
    Broken,
}

#[derive(Clone)]
struct Effect {
    id: u64,
    visual: Visual,
    ability: u32,
    source: EntityRef,
    target: Option<EntityRef>,
    ground: Option<V>,
    /// The units a chain struck, in order; for a beam, its farthest victim.
    chain: Vec<EntityRef>,
    start: f64,
    /// Seconds a timed effect lives; `None` while it follows a cast, aura or guard.
    duration: Option<f64>,
}

#[derive(Clone, Copy)]
pub struct Anchor {
    pub feet: V,
    pub centre: f64,
    pub yaw: f64,
    /// Where its spell starts, the staff's head or the palm (#612); `None` outside the caster
    /// clips or before its client posed one.
    pub channel: Option<V>,
    /// The full bend of the basic strike it draws, radians up (#1315): its slash trail bends the
    /// same (#1817). `None` while it draws none.
    pub strike_pitch: Option<f64>,
}

impl Anchor {
    /// Where a beam, drain or chain leaves or reaches the caster: its spell's channel point,
    /// or else its chest.
    fn spell(&self) -> V {
        self.channel
            .unwrap_or([self.feet[0], self.centre + 0.3, self.feet[2]])
    }
}

#[derive(Clone, Copy)]
struct ActorAction {
    stance: Stance,
    start: f64,
    duration: f64,
    hold: bool,
    ability: u32,
    release: bool,
    /// The viewer's own projected cast progress, which wins over the clock.
    projected: Option<f64>,
}

const MAX_EFFECTS: usize = 24;
const ACTION_SECONDS: f64 = 0.3;
const SWEEP_SECONDS: f64 = 0.34;
/// How long a basic strike's trail lasts past its contact: its follow-through frames and the
/// afterimage behind them (#1802).
const SLASH_TAIL_SECONDS: f64 = 0.04 + super::sword::TRAIL_SECONDS;

/// A yaw in radians as the zone's facing.
fn facing(yaw: f64) -> u16 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let facing = (yaw.rem_euclid(TAU) / TAU * 65_536.).round() as u32;
    #[allow(clippy::cast_possible_truncation)]
    let facing = (facing % 65_536) as u16;
    facing
}

/// A bend in radians as a trace's pitch units (a quarter turn is 16 384).
fn pitch_units(radians: f64) -> i16 {
    #[allow(clippy::cast_possible_truncation)]
    let pitch = (radians / TAU * 65_536.).round() as i16;
    pitch
}

/// A measured slash's ribbon `geometry` as a glowing, double-sided draw (#1802).
fn slash_draw(
    prefix: &str,
    geometry: crate::geometry::Geometry,
    colour: u32,
    opacity: f32,
) -> Draw {
    Draw {
        id: format!("{prefix}-slash"),
        resource_key: format!("{prefix}-slash:{opacity:.3}"),
        geometry: std::sync::Arc::new(geometry),
        model: model(Frame { p: [0.; 3], q: IQ }, [1.; 3]),
        material: crate::Material {
            color: rgb(colour),
            emissive: [0.35, 0.3, 0.2],
            opacity,
            unlit: true,
            double_sided: true,
            ground: None,
            water: None,
        },
    }
}
const BLOCK_SECONDS: f64 = 0.45;
/// How long the flash between two units that struck each other at once shows (#1912).
const MUTUAL_IMPACT_SECONDS: f64 = 0.35;
/// A timed landing strike's dust burst (#928).
const REWARD_BURST_SECONDS: f64 = 0.45;
const DANGER_BURST_SECONDS: f64 = 0.35;
const FROST_NOVA: u32 = 10;
const BLIZZARD: u32 = 12;
const LIGHTNING_BEAM: u32 = 22;
/// The beam's reach and the cone's, metres (the zone's 20 m and 8 m).
const BEAM_METRES: f64 = 20.;
const CONE_METRES: f64 = 8.;
const CONE_HALF_ANGLE: f64 = PI / 6.;
const BARRIER: u32 = 11;
const DRAIN_LIFE: u32 = 28;
const BONE_SHIELD: u32 = 29;
const HOLY_BEAM: u32 = 36;
const DIVINE_SHIELD: u32 = 37;
const BARKSKIN: u32 = 41;
/// Vines rise this long (#934). Every condition plays its end this long once the zone lifts
/// it, early or on time (#956), the length of the root and freeze art's end clips, and wanes to
/// this fraction of its strength over the aura's life.
const ROOTS_GROW_SECONDS: f64 = 0.5;
const CONDITION_END_SECONDS: f64 = 0.35;
const CONDITION_WANE: f64 = 0.45;
/// Corruption's shadow violet and dark core; poison's green and its sickly pool.
const CORRUPTION_COLOUR: u32 = 0x8a4dff;
const CORRUPTION_CORE: u32 = 0x2a1238;
const POISON_COLOUR: u32 = 0x8fe05a;
const POISON_POOL: u32 = 0x5f8a2a;
const ROOTS_COLOUR: u32 = 0x6b8a3a;
const FROST_COLOUR: u32 = 0x8fd8ff;
/// A quarry mark outlasts the minions' last swing at it by this long; a minion's threat
/// pulse its last hit (#934).
const QUARRY_SECONDS: f64 = 3.;
const THREATENED_SECONDS: f64 = 1.;
/// Call Companion's leaf green marks the quarry; a hit minion pulses red.
const QUARRY_COLOUR: u32 = 0x7fc46a;
const THREATENED_COLOUR: u32 = 0xe0483a;
/// The zone's guard coverage is centred 30° toward the shield (left) side of the facing.
const GUARD_SIDE: f64 = PI / 6.;

#[derive(Default)]
pub struct Effects {
    effects: Vec<Effect>,
    next: u64,
    actions: BTreeMap<EntityRef, ActorAction>,
    casts: BTreeMap<EntityRef, ActorAction>,
    dead: BTreeSet<EntityRef>,
    /// The attack each beast began last (#1770), which its miss winds it after.
    attacks: BTreeMap<EntityRef, CreatureAttack>,
    last_tick: Option<u64>,
    session: Option<(u32, u32, u64)>,
    /// Every landed sword blow's contact kept on its target (#1817): the combat sandbox reads a
    /// fight from them afterwards. Empty unless [`Self::keep_hits`] keeps them.
    kept: VecDeque<Kept>,
    keep_hits: bool,
    /// The one reversible local contact effect, never part of kept hit history.
    provisional_contact: Option<u64>,
    /// ID, source and start of the basic trail that accompanied a provisional clip.
    provisional_slash: Option<(u64, EntityRef, f64)>,
    /// Until when each unit's timed swing (#679) draws its own trail.
    timed: BTreeMap<EntityRef, f64>,
}

/// A landed blow's contact kept on its target (#1817).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    source: EntityRef,
    target: EntityRef,
    landed: super::combat_marks::Landed,
    part: mmorpg_core::hurt::BodyPart,
}

/// The most contacts kept at once; older ones give way.
pub const MAX_KEPT: usize = 96;
/// How long a landed blow's mark shows in play, in seconds.
const CONTACT_SECONDS: f64 = 0.45;

/// The colour a struck part's kept mark takes: head red, torso amber, limbs green, tail and wing
/// blue.
const fn part_colour(part: mmorpg_core::hurt::BodyPart) -> u32 {
    use mmorpg_core::hurt::BodyPart::{Arm, Head, Leg, Tail, Torso, Wing};
    match part {
        Head => 0xff4a4a,
        Torso => 0xffb23e,
        Arm | Leg => 0x6be06b,
        Tail | Wing => 0x6bb8ff,
    }
}

/// Each ability's caster pose, visual and accent colour.
fn presentation(id: u32) -> (Option<Stance>, Option<Visual>, u32) {
    match id {
        1 => (Some(Stance::Sword), Some(Visual::Swing), 0xe0a15c),
        2 => (Some(Stance::Sword), None, 0x9fb4c8),
        3 => (None, None, 0x7fd08a),
        4 => (Some(Stance::Sword), Some(Visual::Swing), 0xd9a066),
        // The zone's own arrows fly for the shots (#286).
        5 => (Some(Stance::Bow), None, 0xc9b36a),
        6 => (Some(Stance::Bow), None, 0x7fc05a),
        7 => (Some(Stance::Bow), None, 0xb0a58c),
        8 => (None, None, 0xf2c14e),
        9 => (Some(Stance::Staff), Some(Visual::Projectile), 0xff8a3d),
        10 => (Some(Stance::Staff), Some(Visual::Ring), 0x8fd8ff),
        11 => (Some(Stance::Staff), Some(Visual::Bubble), 0xb69cff),
        12 => (Some(Stance::Staff), Some(Visual::Shards), 0xa8e4ff),
        13 => (Some(Stance::Staff), Some(Visual::Projectile), 0x7d9a4a),
        14 => (Some(Stance::Staff), None, 0xe7dcc0),
        15 => (Some(Stance::Bow), None, 0x8a6a4a),
        18 => (Some(Stance::Sword), None, 0x8a7a5a),
        21 => (Some(Stance::Staff), Some(Visual::Cone), 0x9fdcff),
        22 => (Some(Stance::Staff), Some(Visual::Beam), 0xc8dcff),
        23 => (Some(Stance::Staff), Some(Visual::Chain), 0xb9a8ff),
        24 => (Some(Stance::Sword), None, 0xd8452c),
        // The Necromancer (#301): shadow violet bolts, a green curse and drain, a bone ward.
        26 => (Some(Stance::Staff), Some(Visual::Projectile), 0x8a4dff),
        27 => (Some(Stance::Staff), Some(Visual::Projectile), 0x7dff8a),
        28 => (Some(Stance::Staff), Some(Visual::Drain), 0x6fe07a),
        29 => (Some(Stance::Staff), Some(Visual::Bubble), 0xe6dfc8),
        // The Rogue (#302): steel and poison-green dagger swings, a gouge and a rush.
        30 => (Some(Stance::Sword), Some(Visual::Swing), 0xc4c9cc),
        31 => (Some(Stance::Sword), Some(Visual::Swing), 0x8fd14f),
        32 => (Some(Stance::Sword), None, 0xd9b26a),
        33 => (None, None, 0xf2d24e),
        // The Cleric (#303): a gold smite and beam, a soft green-gold renew, a white-gold ward.
        34 => (Some(Stance::Staff), Some(Visual::Projectile), 0xffd65a),
        35 => (Some(Stance::Staff), None, 0xd8f0a0),
        36 => (Some(Stance::Staff), Some(Visual::Beam), 0xffe9a0),
        37 => (Some(Stance::Staff), Some(Visual::Bubble), 0xfff3c8),
        // The Druid (#304): a green wrath, brown-green roots, a leafy rejuvenation, a bark ward.
        38 => (Some(Stance::Staff), Some(Visual::Projectile), 0x7fd65a),
        // Its vines follow the zone's aura (#956), not the cast.
        39 => (Some(Stance::Staff), None, 0x6b8a3a),
        40 => (Some(Stance::Staff), None, 0x9ee07a),
        41 => (Some(Stance::Staff), Some(Visual::Bubble), 0xa07a4a),
        // The Rogue's throws (#290): the zone's own knives, flasks and bombs fly.
        42 => (Some(Stance::Sword), None, 0xc4c9cc),
        43 => (Some(Stance::Sword), None, 0x8fe05a),
        44 => (Some(Stance::Sword), None, 0xffa23a),
        // Raise Skeleton (#295): a bone-white raising cast.
        45 => (Some(Stance::Staff), None, 0xe6dfc8),
        // Call Companion (#296): a leaf-green calling cast.
        46 => (Some(Stance::Staff), None, 0x7fc46a),
        // The movement kit (#294): the Warden's landing ring, the Ranger's hook line and the
        // Arcanist's blink flash at the place it arrives.
        51 => (Some(Stance::Sword), Some(Visual::Ring), 0xc98a4a),
        52 => (Some(Stance::Bow), Some(Visual::Projectile), 0xd8c27a),
        53 => (Some(Stance::Staff), Some(Visual::Ring), 0xb69cff),
        _ => (None, None, 0xffffff),
    }
}

/// Every danger footprint's colour: one warning hue for every special, read beside the fill
/// and the pulse rather than by colour alone.
const DANGER_COLOUR: u32 = 0xe8542c;
/// The wind-up flash's warm white, and the winded stars' pale gold.
const WINDUP_COLOUR: u32 = 0xfff0c8;
const WINDED_COLOUR: u32 = 0xf2d24e;
/// How long a beast's wind-up flash lasts; a strong one longer.
const WINDUP_SECONDS: f64 = 0.35;
const STRONG_WINDUP_SECONDS: f64 = 0.6;

fn timed(visual: Visual) -> Option<f64> {
    match visual {
        Visual::Projectile => Some(0.4),
        Visual::Ring => Some(0.65),
        Visual::Swing => Some(0.28),
        Visual::Cone => Some(0.45),
        Visual::Chain => Some(0.5),
        _ => None,
    }
}

/// Blade height above the feet (metres) per aimed band; the zone's bands are 0–0.6, 0.6–1.3, 1.3–2 m.
fn lane_height(lane: StrikeHeight) -> f64 {
    match lane {
        StrikeHeight::Low => 0.35,
        StrikeHeight::Middle => 0.95,
        StrikeHeight::High => 1.65,
    }
}

impl Effects {
    pub fn clear(&mut self) {
        *self = Self {
            next: self.next,
            keep_hits: self.keep_hits,
            ..Self::default()
        };
    }

    fn add(
        &mut self,
        visual: Visual,
        ability: u32,
        source: EntityRef,
        target: Option<EntityRef>,
        duration: Option<f64>,
        now: f64,
    ) {
        self.next += 1;
        self.effects.push(Effect {
            id: self.next,
            visual,
            ability,
            source,
            target,
            ground: None,
            chain: Vec::new(),
            start: now,
            duration,
        });
        // A full list drops its oldest passing effect before any lasting condition (#956).
        if self.effects.len() > MAX_EFFECTS {
            let oldest = self
                .effects
                .iter()
                .position(|e| !matches!(e.visual, Visual::Condition(_)))
                .unwrap_or(0);
            self.effects.remove(oldest);
        }
    }

    fn begin_slash(
        &mut self,
        source: EntityRef,
        family: mmorpg_core::WeaponFamily,
        variant: mmorpg_core::StrikeVariant,
        contact: u16,
        aim: Option<i16>,
        now: f64,
    ) {
        let contact = f64::from(contact) / f64::from(TICK_HZ);
        self.add(
            Visual::Slash {
                family,
                variant,
                contact,
                aim,
            },
            0,
            source,
            None,
            Some(contact + SLASH_TAIL_SECONDS),
            now,
        );
        self.actions.insert(
            source,
            ActorAction {
                stance: Stance::Sword,
                start: now,
                duration: ACTION_SECONDS,
                hold: false,
                ability: 0,
                release: false,
                projected: None,
            },
        );
    }

    /// The local basic clip and trail start on the same presentation clock.
    pub(super) fn predict_slash(&mut self, event: ZoneEvent, now: f64) {
        if let ZoneEvent::StrikeBegan {
            source,
            family,
            variant,
            contact,
            aim,
        } = event
        {
            self.clear_provisional_slash();
            self.begin_slash(source, family, variant, contact, aim, now);
            self.provisional_slash = Some((self.next, source, now));
        }
    }

    pub(super) fn clear_provisional_slash(&mut self) {
        if let Some((id, source, started)) = self.provisional_slash.take() {
            self.effects.retain(|effect| effect.id != id);
            // Do not remove a later authoritative action on the same actor.
            if self
                .actions
                .get(&source)
                .is_some_and(|action| action.start.to_bits() == started.to_bits())
            {
                self.actions.remove(&source);
            }
        }
    }

    pub(super) fn predict_contact(
        &mut self,
        source: EntityRef,
        target: EntityRef,
        landed: super::combat_marks::Landed,
        now: f64,
    ) {
        self.clear_provisional_contact();
        self.add(
            Visual::Contact { landed },
            0,
            source,
            Some(target),
            Some(CONTACT_SECONDS),
            now,
        );
        self.provisional_contact = Some(self.next);
    }

    pub(super) fn clear_provisional_contact(&mut self) {
        if let Some(id) = self.provisional_contact.take() {
            self.effects.retain(|effect| effect.id != id);
        }
    }

    /// Keep a still-visible predicted flash on confirmation, replacing its geometry with the
    /// authoritative point without replaying the flash. Expired predictions get a fresh flash.
    fn reconcile_contact(
        &mut self,
        source: EntityRef,
        target: EntityRef,
        landed: super::combat_marks::Landed,
        now: f64,
    ) -> bool {
        let Some(id) = self.provisional_contact else {
            return false;
        };
        let Some(effect) = self.effects.iter_mut().find(|effect| {
            effect.id == id && effect.source == source && effect.target == Some(target)
        }) else {
            return false;
        };
        self.provisional_contact = None;
        if now - effect.start >= CONTACT_SECONDS {
            return false;
        }
        effect.visual = Visual::Contact { landed };
        true
    }

    fn shards(
        &mut self,
        source: EntityRef,
        target: Option<EntityRef>,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
    ) {
        if self
            .effects
            .iter()
            .any(|e| e.visual == Visual::Shards && e.source == source)
        {
            return;
        }
        if let Some(a) = target.and_then(|t| anchors.get(&t)) {
            self.add(Visual::Shards, BLIZZARD, source, target, None, now);
            if let Some(effect) = self.effects.last_mut() {
                effect.ground = Some(a.feet);
            }
        }
    }

    /// Lightning Beam or Holy Beam (#303), in the ability's own colour.
    fn beam(&mut self, ability: u32, source: EntityRef, now: f64) {
        if !self
            .effects
            .iter()
            .any(|e| e.visual == Visual::Beam && e.source == source)
        {
            self.add(Visual::Beam, ability, source, None, None, now);
        }
    }

    fn drain(&mut self, source: EntityRef, target: Option<EntityRef>, now: f64) {
        if target.is_some()
            && !self
                .effects
                .iter()
                .any(|e| e.visual == Visual::Drain && e.source == source)
        {
            self.add(Visual::Drain, DRAIN_LIFE, source, target, None, now);
        }
    }

    /// The zone put `condition` on `target` for `seconds` (#956): it starts, or a refresh holds
    /// the one already shown that long from now without starting it over.
    fn afflict(
        &mut self,
        condition: Condition,
        ability: u32,
        source: EntityRef,
        target: EntityRef,
        seconds: f64,
        now: f64,
    ) {
        let visual = Visual::Condition(condition);
        match self
            .effects
            .iter_mut()
            .find(|e| e.visual == visual && e.target == Some(target))
        {
            Some(effect) => {
                effect.source = source;
                effect.ability = ability;
                effect.duration = Some(now - effect.start + seconds);
            }
            None => self.add(visual, ability, source, Some(target), Some(seconds), now),
        }
    }

    /// Each condition `lifted` picks plays its end now: the zone lifted it.
    fn lift(&mut self, lifted: impl Fn(&Effect) -> bool, now: f64) {
        for effect in &mut self.effects {
            if matches!(effect.visual, Visual::Condition(_)) && lifted(effect) {
                let end = now - effect.start + CONDITION_END_SECONDS;
                effect.duration = Some(effect.duration.map_or(end, |d| d.min(end)));
            }
        }
    }

    /// The root `entity` is held by now, if any: the one shown on it longest.
    #[must_use]
    pub fn rooted(&self, entity: EntityRef, now: f64) -> Option<Condition> {
        self.effects.iter().find_map(|e| match e.visual {
            Visual::Condition(condition)
                if condition.roots()
                    && e.target == Some(entity)
                    && e.duration
                        .is_some_and(|d| now - e.start < d - CONDITION_END_SECONDS) =>
            {
                Some(condition)
            }
            _ => None,
        })
    }

    /// Holds `visual` of `source` for `seconds` more, on `target`: a minion marks one quarry at
    /// a time.
    fn mark(
        &mut self,
        visual: Visual,
        source: EntityRef,
        target: Option<EntityRef>,
        seconds: f64,
        now: f64,
    ) {
        self.effects
            .retain(|e| e.visual != visual || e.source != source || e.target == target);
        match self
            .effects
            .iter_mut()
            .find(|e| e.visual == visual && e.source == source)
        {
            Some(effect) => effect.duration = Some(now - effect.start + seconds),
            None => self.add(visual, 0, source, target, Some(seconds), now),
        }
    }

    /// A creature special's footprint on `source` ends at once: it resolved, was interrupted or
    /// its caster died.
    fn end_danger(&mut self, source: EntityRef) {
        self.effects.retain(|e| {
            !matches!(e.visual, Visual::Danger { burst: false, .. }) || e.source != source
        });
    }

    /// The beasts' readable threats in `s` (#1770): each attack beginning flashes on its beast,
    /// strongly for a heavy attack or a set-piece charge; a beast whose charge or heavy attack
    /// missed the viewer (or its minion) shows the winded stars for the zone's punish window.
    /// `family` names a creature's family.
    fn beasts(
        &mut self,
        s: &ZoneSnapshot,
        now: f64,
        family: &impl Fn(EntityRef) -> Option<CreatureFamily>,
    ) {
        for event in &s.events {
            match *event {
                ZoneEvent::CreatureAttackBegan { source, attack, .. } => {
                    let Some(family) = family(source) else {
                        continue;
                    };
                    self.attacks.insert(source, attack);
                    let strong =
                        attack == CreatureAttack::Heavy || mmorpg_core::lunge(family).is_some();
                    let seconds = if strong {
                        STRONG_WINDUP_SECONDS
                    } else {
                        WINDUP_SECONDS
                    };
                    self.effects.retain(|e| {
                        !matches!(e.visual, Visual::WindUp { .. } | Visual::Winded)
                            || e.source != source
                    });
                    self.add(
                        Visual::WindUp { strong },
                        0,
                        source,
                        None,
                        Some(seconds),
                        now,
                    );
                }
                ZoneEvent::Miss {
                    source: source @ EntityRef::Creature(_),
                    ..
                } => {
                    let (Some(family), Some(&attack)) = (family(source), self.attacks.get(&source))
                    else {
                        continue;
                    };
                    if let Some(ticks) = mmorpg_core::winded_ticks(family, attack) {
                        let seconds = f64::from(ticks) / f64::from(TICK_HZ);
                        self.mark(Visual::Winded, source, None, seconds, now);
                    }
                }
                _ => {}
            }
        }
    }

    /// Consumes one received projection; identities never share animation state. `family`
    /// names a creature's family, for its beast cues.
    pub fn push(
        &mut self,
        s: &ZoneSnapshot,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
        material_contacts: &[Option<EntityRef>],
        family: impl Fn(EntityRef) -> Option<CreatureFamily>,
        matched: [Option<usize>; 2],
    ) {
        let session = (s.zone_id.get(), s.viewer_id, s.content_revision);
        if self.session != Some(session) || self.last_tick.is_some_and(|tick| s.tick < tick) {
            self.clear();
            self.session = Some(session);
        }
        if self.last_tick != Some(s.tick) {
            self.last_tick = Some(s.tick);
            self.spawn(s, now, anchors, material_contacts, matched);
            self.beasts(s, now, &family);
        }
        self.sync(s, now, anchors);
    }

    fn spawn(
        &mut self,
        s: &ZoneSnapshot,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
        material_contacts: &[Option<EntityRef>],
        [matched_start, matched_impact]: [Option<usize>; 2],
    ) {
        let matched = matched_impact.and_then(|index| match s.events.get(index).copied() {
            Some(ZoneEvent::DamageDealt { source, target, .. }) => Some((source, target)),
            _ => None,
        });
        let visible: BTreeSet<_> = s.entities.iter().map(|e| e.entity()).collect();
        self.dead = s
            .entities
            .iter()
            .filter(|e| e.flags.dead)
            .map(|e| e.entity())
            .collect();
        let gone = |e: &EntityRef| !visible.contains(e);
        for actions in [&mut self.actions, &mut self.casts] {
            actions.retain(|e, _| !gone(e));
        }
        self.attacks.retain(|e, _| !gone(e));
        self.effects
            .retain(|e| !gone(&e.source) && e.target.is_none_or(|t| !gone(&t)));
        self.kept.retain(|kept| !gone(&kept.target));
        self.timed.retain(|unit, _| !gone(unit));
        // Blows whose contact the zone announced (#1817) flash where they landed, not at the chest.
        let contacted: BTreeSet<(EntityRef, EntityRef)> = s
            .events
            .iter()
            .filter_map(|event| match *event {
                ZoneEvent::StrikeContact { source, target, .. } => Some((source, target)),
                _ => None,
            })
            .collect();
        for (index, event) in s.events.iter().enumerate() {
            match *event {
                // A player's basic strike swings from its wind-up (#885), not again on contact.
                ZoneEvent::AttackPerformed {
                    source: EntityRef::Player(_),
                    ..
                } => {}
                ZoneEvent::SwingBegan {
                    source,
                    startup,
                    active,
                    ..
                } => {
                    let ticks = f64::from(startup) + f64::from(active);
                    self.timed
                        .insert(source, now + ticks / f64::from(TICK_HZ) + 0.4);
                }
                ZoneEvent::StrikeContact {
                    source,
                    target,
                    offset,
                    part,
                    yaw,
                    rise,
                } => {
                    let landed = super::combat_marks::Landed { offset, yaw, rise };
                    if matched != Some((source, target))
                        || !self.reconcile_contact(source, target, landed, now)
                    {
                        self.add(
                            Visual::Contact { landed },
                            0,
                            source,
                            Some(target),
                            Some(CONTACT_SECONDS),
                            now,
                        );
                    }
                    self.retain_contact(Kept {
                        source,
                        target,
                        landed,
                        part,
                    });
                }
                ZoneEvent::StrikeBegan {
                    source: source @ EntityRef::Player(_),
                    family,
                    variant,
                    contact,
                    aim,
                } => {
                    // A matching acknowledgement adopts the existing trail. Restarting it
                    // here would put the blade ribbon one network round trip behind the clip.
                    if self
                        .provisional_slash
                        .is_some_and(|(_, actor, _)| actor == source)
                    {
                        if matched_start == Some(index) {
                            self.provisional_slash = None;
                            continue;
                        }
                        self.clear_provisional_slash();
                    }
                    self.begin_slash(source, family, variant, contact, aim, now);
                }
                ZoneEvent::AttackPerformed { source, .. }
                | ZoneEvent::StrikeBegan { source, .. } => {
                    self.actions.insert(
                        source,
                        ActorAction {
                            stance: Stance::Sword,
                            start: now,
                            duration: ACTION_SECONDS,
                            hold: false,
                            ability: 0,
                            release: false,
                            projected: None,
                        },
                    );
                }
                ZoneEvent::CastStarted {
                    source,
                    target,
                    ability,
                    ticks,
                } => {
                    let id = ability.get();
                    if let Some(stance) = presentation(id).0 {
                        self.casts.insert(
                            source,
                            ActorAction {
                                stance,
                                start: now,
                                duration: f64::from(ticks) / f64::from(TICK_HZ),
                                hold: true,
                                ability: id,
                                release: false,
                                projected: None,
                            },
                        );
                    }
                    if id == BLIZZARD {
                        self.shards(source, target, now, anchors);
                    }
                    // The footprint fills over the zone's wind-up and ends with it (#1770): a
                    // resolution bursts it, an interrupt or death takes it away.
                    if matches!(source, EntityRef::Creature(_))
                        && let Some(footprint) = Footprint::of(id)
                    {
                        self.end_danger(source);
                        let warning = Visual::Danger {
                            footprint,
                            burst: false,
                        };
                        let seconds = f64::from(ticks) / f64::from(TICK_HZ);
                        self.add(warning, id, source, None, Some(seconds), now);
                    }
                    if matches!(id, LIGHTNING_BEAM | HOLY_BEAM) {
                        self.beam(id, source, now);
                    }
                    if id == DRAIN_LIFE {
                        self.drain(source, target, now);
                    }
                }
                ZoneEvent::AbilityUsed {
                    source,
                    target,
                    ability,
                } => {
                    let id = ability.get();
                    let (stance, visual, _) = presentation(id);
                    let release = self.casts.get(&source).is_some_and(|c| c.ability == id);
                    if release {
                        self.casts.remove(&source);
                    }
                    if let Some(stance) = stance {
                        self.actions.insert(
                            source,
                            ActorAction {
                                stance,
                                start: now,
                                duration: ACTION_SECONDS,
                                hold: false,
                                ability: id,
                                release,
                                projected: None,
                            },
                        );
                    }
                    if let Some(visual) = visual
                        && let Some(duration) = timed(visual)
                    {
                        self.add(visual, id, source, target, Some(duration), now);
                    }
                    if matches!(source, EntityRef::Creature(_))
                        && let Some(footprint) = Footprint::of(id)
                    {
                        self.end_danger(source);
                        let burst = Visual::Danger {
                            footprint,
                            burst: true,
                        };
                        self.add(burst, id, source, None, Some(DANGER_BURST_SECONDS), now);
                    }
                }
                ZoneEvent::StrikeSwept {
                    source,
                    target,
                    ability,
                    aim,
                } => {
                    // The zone's outcome, not the input, drives the sweep: its aim, and hit or whiff.
                    self.actions.insert(
                        source,
                        ActorAction {
                            stance: Stance::Sword,
                            start: now,
                            duration: SWEEP_SECONDS,
                            hold: false,
                            ability: ability.get(),
                            release: false,
                            projected: None,
                        },
                    );
                    self.add(
                        Visual::Sweep {
                            aim,
                            hit: target.is_some(),
                        },
                        ability.get(),
                        source,
                        target,
                        Some(SWEEP_SECONDS),
                        now,
                    );
                }
                ZoneEvent::StrikeRewarded {
                    source,
                    reward,
                    ticks,
                } => {
                    let follow_up = reward == mmorpg_core::StrikeReward::FollowUp;
                    let seconds = if follow_up {
                        f64::from(ticks) / f64::from(TICK_HZ)
                    } else {
                        REWARD_BURST_SECONDS
                    };
                    self.add(
                        Visual::Reward { follow_up },
                        0,
                        source,
                        None,
                        Some(seconds),
                        now,
                    );
                }
                ZoneEvent::Blocked {
                    source,
                    target,
                    lane,
                    ..
                }
                | ZoneEvent::GuardBroken {
                    source,
                    target,
                    lane,
                    ..
                } => {
                    // The defender's shield meets the blow at the zone's lane, facing the attacker.
                    let broken = matches!(event, ZoneEvent::GuardBroken { .. });
                    self.add(
                        Visual::Block { lane, broken },
                        0,
                        target,
                        Some(source),
                        Some(BLOCK_SECONDS),
                        now,
                    );
                }
                ZoneEvent::MutualImpact { source, target } => {
                    self.add(
                        Visual::MutualImpact,
                        0,
                        source,
                        Some(target),
                        Some(MUTUAL_IMPACT_SECONDS),
                        now,
                    );
                }
                ZoneEvent::Interrupted {
                    target, ability, ..
                } => {
                    let id = ability.get();
                    if self.casts.get(&target).is_some_and(|c| c.ability == id) {
                        self.casts.remove(&target);
                    }
                    if self.actions.get(&target).is_some_and(|a| a.ability == id) {
                        self.actions.remove(&target);
                    }
                    if Footprint::of(id).is_some() {
                        self.end_danger(target);
                    }
                }
                ZoneEvent::DamageDealt {
                    source,
                    target,
                    amount,
                    critical,
                }
                | ZoneEvent::DamageTaken {
                    source,
                    target,
                    amount,
                    critical,
                }
                | ZoneEvent::DamageObserved {
                    source,
                    target,
                    amount,
                    critical,
                } if amount > 0
                    && !contacted.contains(&(source, target))
                    && (source != EntityRef::Player(s.viewer_id)
                        || !material_contacts.contains(&Some(target))) =>
                {
                    self.add(
                        Visual::Impact { critical },
                        0,
                        source,
                        Some(target),
                        // The flash lasts the combat feel's (#1764).
                        Some(mmorpg_core::combat_feel().feedback.flash_seconds),
                        now,
                    );
                }
                // Corruption, poison and roots (#956) hold on the unit the zone reports them
                // applied to, as long as it says, and end when it lifts them (#933, #934).
                ZoneEvent::AuraApplied {
                    source,
                    target,
                    ability,
                    ticks,
                } => {
                    if let Some(condition) = Condition::of(ability) {
                        let seconds = f64::from(ticks) / f64::from(TICK_HZ);
                        self.afflict(condition, ability.get(), source, target, seconds, now);
                    }
                }
                ZoneEvent::AuraRemoved {
                    target, ability, ..
                } => {
                    if let Some(condition) = Condition::of(ability) {
                        let visual = Visual::Condition(condition);
                        self.lift(|e| e.visual == visual && e.target == Some(target), now);
                    }
                }
                // A dead unit sheds its conditions at once; the zone forgets those a dead caster
                // put on others without a word, so they end too.
                ZoneEvent::Died { entity, .. } => {
                    self.dead.insert(entity);
                    self.effects.retain(|e| {
                        !matches!(e.visual, Visual::Quarry | Visual::Threatened)
                            || (e.source != entity && e.target != Some(entity))
                    });
                    self.effects.retain(|e| {
                        !matches!(e.visual, Visual::Condition(_)) || e.target != Some(entity)
                    });
                    self.lift(|e| e.source == entity, now);
                    self.end_danger(entity);
                    self.effects
                        .retain(|e| e.visual != Visual::Winded || e.source != entity);
                }
                _ => {}
            }
            // Only a summoner hears of its own minions' swings and wounds (#934): the unit they
            // fight is marked, and a hit minion pulses.
            match *event {
                ZoneEvent::DamageDealt {
                    source: source @ EntityRef::Minion(_),
                    target,
                    ..
                }
                | ZoneEvent::Miss {
                    source: source @ EntityRef::Minion(_),
                    target,
                } => {
                    self.mark(Visual::Quarry, source, Some(target), QUARRY_SECONDS, now);
                }
                ZoneEvent::DamageTaken {
                    target: minion @ EntityRef::Minion(_),
                    amount,
                    ..
                } if amount > 0 => {
                    self.mark(Visual::Threatened, minion, None, THREATENED_SECONDS, now);
                }
                _ => {}
            }
        }
        // Chain and beam victims, in the zone's order: every unit their caster damaged this tick.
        for event in &s.events {
            if let ZoneEvent::DamageDealt {
                source,
                target,
                amount,
                ..
            }
            | ZoneEvent::DamageObserved {
                source,
                target,
                amount,
                ..
            } = *event
                && amount > 0
                && let Some(effect) = self.effects.iter_mut().rev().find(|e| {
                    e.source == source
                        && ((e.visual == Visual::Chain && e.start == now)
                            || e.visual == Visual::Beam)
                })
            {
                if effect.visual == Visual::Beam {
                    effect.chain = vec![target];
                } else if !effect.chain.contains(&target) {
                    effect.chain.push(target);
                }
            }
        }
        // Death wins even when the same projection also contains an accepted attempt.
        for entity in &self.dead {
            self.actions.remove(entity);
            self.casts.remove(entity);
        }
    }

    /// Only the viewer's continuously projected cast, auras and guard reconstruct bound effects.
    fn sync(&mut self, s: &ZoneSnapshot, now: f64, anchors: &BTreeMap<EntityRef, Anchor>) {
        let viewer = EntityRef::Player(s.viewer_id);
        let cast = s.viewer.cast;
        match cast.and_then(|c| presentation(c.ability.get()).0.map(|stance| (c, stance))) {
            Some((c, stance)) if !s.viewer.dead => {
                self.casts.insert(
                    viewer,
                    ActorAction {
                        stance,
                        start: now - f64::from(c.elapsed) / f64::from(TICK_HZ),
                        duration: f64::from(c.total) / f64::from(TICK_HZ),
                        hold: true,
                        ability: c.ability.get(),
                        release: false,
                        projected: Some(if c.total > 0 {
                            f64::from(c.elapsed) / f64::from(c.total)
                        } else {
                            1.
                        }),
                    },
                );
            }
            _ => {
                self.casts.remove(&viewer);
            }
        }
        // Arcane Barrier, Bone Shield (#301), Divine Shield (#303) or Barkskin (#304): the viewer's
        // absorb ward, in its own colour.
        let ward = if s.viewer.dead {
            None
        } else {
            s.auras
                .iter()
                .find(|a| {
                    matches!(
                        a.ability.get(),
                        BARRIER | BONE_SHIELD | DIVINE_SHIELD | BARKSKIN
                    ) && a.kind == AuraKind::Absorb
                })
                .map(|a| a.ability.get())
        };
        let casts = &self.casts;
        self.effects.retain(|e| {
            if e.duration.is_some() || matches!(e.visual, Visual::Guard { .. }) {
                return true;
            }
            if e.visual == Visual::Shards {
                return casts.get(&e.source).is_some_and(|c| c.ability == BLIZZARD);
            }
            if e.visual == Visual::Beam {
                return casts.get(&e.source).is_some_and(|c| c.ability == e.ability);
            }
            if e.visual == Visual::Drain {
                return casts
                    .get(&e.source)
                    .is_some_and(|c| c.ability == DRAIN_LIFE);
            }
            e.source == viewer && ward == Some(e.ability)
        });
        if cast.is_some_and(|c| c.channel && c.ability.get() == BLIZZARD) && !s.viewer.dead {
            self.shards(viewer, s.viewer.target, now, anchors);
        }
        if let Some(c) = cast
            && c.channel
            && matches!(c.ability.get(), LIGHTNING_BEAM | HOLY_BEAM)
            && !s.viewer.dead
        {
            self.beam(c.ability.get(), viewer, now);
        }
        if cast.is_some_and(|c| c.channel && c.ability.get() == DRAIN_LIFE) && !s.viewer.dead {
            self.drain(viewer, s.viewer.target, now);
        }
        // The raised shield follows the zone's guard: its lane, and protecting, suspended or broken.
        let shown = if s.viewer.dead {
            None
        } else {
            s.viewer.guard.raised.map(|lane| {
                let state = if s.viewer.guard.broken > 0 {
                    GuardState::Broken
                } else if s.viewer.guard.protecting {
                    GuardState::Protecting
                } else {
                    GuardState::Suspended
                };
                Visual::Guard { lane, state }
            })
        };
        match (
            shown,
            self.effects
                .iter_mut()
                .find(|e| matches!(e.visual, Visual::Guard { .. })),
        ) {
            (None, _) => self
                .effects
                .retain(|e| !matches!(e.visual, Visual::Guard { .. })),
            (Some(visual), Some(raised)) => raised.visual = visual,
            (Some(visual), None) => self.add(visual, 0, viewer, None, None, now),
        }
        if let Some(ward) = ward
            && !self
                .effects
                .iter()
                .any(|e| e.visual == Visual::Bubble && e.source == viewer)
        {
            self.add(Visual::Bubble, ward, viewer, None, None, now);
        }
    }

    /// The action `entity` plays at `now`, if any; NPCs and the dead play none.
    #[must_use]
    pub fn action_for(&self, entity: EntityRef, now: f64) -> Option<Action> {
        if matches!(entity, EntityRef::Npc(_)) || self.dead.contains(&entity) {
            return None;
        }
        for action in [self.actions.get(&entity), self.casts.get(&entity)]
            .into_iter()
            .flatten()
        {
            if let Some(progress) = action.projected {
                return Some(Action {
                    stance: action.stance,
                    progress: progress.min(1.),
                    hold: true,
                });
            }
            let elapsed = now - action.start;
            if elapsed >= action.duration {
                continue;
            }
            let progress = (elapsed / action.duration.max(0.001)).clamp(0., 1.);
            return Some(Action {
                stance: action.stance,
                progress: if action.release {
                    0.5 + progress / 2.
                } else {
                    progress
                },
                hold: action.hold,
            });
        }
        None
    }

    /// The viewer's own cast, draw or swing over its locomotion.
    #[must_use]
    pub fn action(&self, s: &ZoneSnapshot, now: f64) -> Option<Action> {
        if s.viewer.dead {
            return None;
        }
        if let Some(c) = s.viewer.cast
            && let Some(stance) = presentation(c.ability.get()).0
        {
            return Some(Action {
                stance,
                progress: if c.total > 0 {
                    (f64::from(c.elapsed) / f64::from(c.total)).min(1.)
                } else {
                    1.
                },
                hold: true,
            });
        }
        self.action_for(EntityRef::Player(s.viewer_id), now)
    }

    /// Draws of every live effect at `now`; stable IDs, only transforms change. With `kit`, the
    /// client draws the strike and spell bundles (#894): beams go there as stretched segments,
    /// roots and freezes as their hold loop and end (#956), and the hit flashes and Frost Nova's
    /// ring leave to their pooled effects.
    /// Keeps every landed blow's contact on its target (#1817), or lets them go: the combat
    /// sandbox keeps them so a fight reads afterwards.
    pub fn keep_hits(&mut self, keep: bool) {
        self.keep_hits = keep;
        if !keep {
            self.kept.clear();
        }
    }

    fn retain_contact(&mut self, contact: Kept) {
        if self.keep_hits {
            if self.kept.len() == MAX_KEPT {
                self.kept.pop_front();
            }
            self.kept.push_back(contact);
        }
    }

    /// Replaces only the retained debug history, never spawning transient flashes or reactions.
    /// Playback calls this after its newest projection, including after a backward seek.
    pub(super) fn replace_hit_marks(&mut self, events: &[ZoneEvent]) {
        self.kept.clear();
        for &event in events {
            if let ZoneEvent::StrikeContact {
                source,
                target,
                offset,
                part,
                yaw,
                rise,
            } = event
            {
                self.retain_contact(Kept {
                    source,
                    target,
                    landed: super::combat_marks::Landed { offset, yaw, rise },
                    part,
                });
            }
        }
    }

    /// The contacts kept (#1817): striker, target, its struck part and where on it, oldest first.
    #[must_use]
    pub fn kept_hits(&self) -> Vec<(EntityRef, EntityRef, mmorpg_core::hurt::BodyPart, [i16; 3])> {
        self.kept
            .iter()
            .map(|kept| (kept.source, kept.target, kept.part, kept.landed.offset))
            .collect()
    }

    pub fn nodes(
        &mut self,
        r: &mut Resources,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
        mut kit: Option<&mut Vec<Instance>>,
    ) -> Vec<Draw> {
        for actions in [&mut self.actions, &mut self.casts] {
            actions.retain(|_, a| a.projected.is_some() || now - a.start < a.duration);
        }
        let casts = &self.casts;
        self.effects.retain(|e| match e.duration {
            Some(d) => now - e.start < d,
            None => {
                casts.get(&e.source).is_some_and(|c| c.ability == e.ability)
                    || matches!(e.visual, Visual::Bubble | Visual::Guard { .. })
            }
        });
        let mut out = Vec::new();
        // The measured slashes' trails (#1802), drawn after the primitives.
        let mut trails = Vec::new();
        for e in &self.effects {
            if kit.is_some()
                && (matches!(e.visual, Visual::Impact { .. })
                    || (e.visual == Visual::Ring && e.ability == FROST_NOVA))
            {
                continue;
            }
            let age = now - e.start;
            let t = e.duration.map_or(0., |d| (age / d).clamp(0., 1.));
            let source = anchors.get(&e.source);
            let target = e.target.and_then(|t| anchors.get(&t));
            let color = presentation(e.ability).2;
            let prefix = format!("fx-{}", e.id);
            let mut add = |suffix: &str,
                           p: Primitive,
                           c: u32,
                           position: V,
                           q: Q,
                           opacity: f32,
                           unlit: bool| {
                let mut d =
                    r.primitive(format!("{prefix}-{suffix}"), p, c, Frame { p: position, q });
                d.material.opacity = opacity;
                d.material.unlit = unlit;
                out.push(d);
            };
            let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
            match e.visual {
                Visual::Projectile => {
                    if let (Some(s), Some(d)) = (source, target) {
                        let position = |t: f64| {
                            [
                                lerp(s.feet[0], d.feet[0], t),
                                lerp(s.centre, d.centre, t) + (PI * t).sin() * 0.5,
                                lerp(s.feet[2], d.feet[2], t),
                            ]
                        };
                        add(
                            "core",
                            Primitive::Ball(0.2),
                            color,
                            position(t),
                            IQ,
                            1.,
                            false,
                        );
                        add(
                            "trail",
                            Primitive::Ball(0.12),
                            0xfff2c4,
                            position((t - 0.12).max(0.)),
                            IQ,
                            0.7,
                            false,
                        );
                    }
                }
                Visual::Ring => {
                    if let Some(s) = source {
                        let radius = (8. * (1. - (1. - t) * (1. - t))).max(0.3);
                        for i in 0..20 {
                            let a = f64::from(i) / 20. * TAU;
                            add(
                                &format!("ring-{i}"),
                                Primitive::Box([0.5, 0.14, 0.18]),
                                color,
                                [
                                    s.feet[0] + a.sin() * radius,
                                    s.feet[1] + 0.2,
                                    s.feet[2] + a.cos() * radius,
                                ],
                                qa(1, a + PI / 2.),
                                0.8,
                                false,
                            );
                        }
                    }
                }
                Visual::Reward { follow_up } => {
                    if let Some(s) = source {
                        // The landing's gold dust spreads and fades; the follow-up's pale ring pulses
                        // tight around the feet until its window closes.
                        let (radius, colour, opacity) = if follow_up {
                            (0.75, 0xd8f0ff, (0.55 + 0.3 * (age * 24.).sin()) as f32)
                        } else {
                            (0.4 + 1.4 * t, 0xffd36b, 0.9 * (1. - t) as f32)
                        };
                        for i in 0..16 {
                            let a = f64::from(i) / 16. * TAU;
                            add(
                                &format!("reward-{i}"),
                                Primitive::Box([0.3, 0.05, 0.1]),
                                colour,
                                [
                                    s.feet[0] + a.sin() * radius,
                                    s.feet[1] + 0.08,
                                    s.feet[2] + a.cos() * radius,
                                ],
                                qa(1, a + PI / 2.),
                                opacity,
                                true,
                            );
                        }
                    }
                }
                Visual::Danger { footprint, burst } => {
                    if let Some(s) = source {
                        // The warning's edge pulses gently while a second edge grows out from
                        // the caster to meet it as the wind-up runs out (#1770); the burst
                        // flares and fades at the edge.
                        let opacity = if burst {
                            0.9 * (1. - t) as f32
                        } else {
                            (0.5 + 0.15 * (age * 6.).sin()) as f32
                        };
                        let edge = footprint.edge(s.feet, s.yaw, 1., 0.5);
                        for (i, (at, yaw)) in edge.into_iter().enumerate() {
                            add(
                                &format!("danger-{i}"),
                                Primitive::Box([0.5, 0.05, 0.14]),
                                DANGER_COLOUR,
                                [at[0], at[1] + 0.06, at[2]],
                                qa(1, yaw),
                                opacity,
                                true,
                            );
                        }
                        if !burst {
                            let fill = footprint.edge(s.feet, s.yaw, t.max(0.05), 0.5);
                            for (i, (at, yaw)) in fill.into_iter().enumerate() {
                                add(
                                    &format!("fill-{i}"),
                                    Primitive::Box([0.45, 0.04, 0.1]),
                                    DANGER_COLOUR,
                                    [at[0], at[1] + 0.05, at[2]],
                                    qa(1, yaw),
                                    (0.25 + 0.45 * t) as f32,
                                    true,
                                );
                            }
                        }
                    }
                }
                Visual::WindUp { strong } => {
                    if let Some(s) = source {
                        // A flash on the beast and a ring kicked up at its feet: larger and
                        // longer for a heavy attack or a charge.
                        let size = if strong { 1. } else { 0.6 };
                        let fade = (1. - t) as f32;
                        add(
                            "windup-flash",
                            Primitive::Ball(0.18 * size * (1. + t)),
                            WINDUP_COLOUR,
                            [s.feet[0], s.centre + 0.35 * size, s.feet[2]],
                            IQ,
                            0.85 * fade,
                            true,
                        );
                        let radius = (0.5 + 0.9 * t) * size;
                        for i in 0..12 {
                            let a = f64::from(i) / 12. * TAU;
                            add(
                                &format!("windup-{i}"),
                                Primitive::Box([0.22 * size, 0.04, 0.08]),
                                WINDUP_COLOUR,
                                [
                                    s.feet[0] + a.sin() * radius,
                                    s.feet[1] + 0.05,
                                    s.feet[2] + a.cos() * radius,
                                ],
                                qa(1, a + PI / 2.),
                                0.7 * fade,
                                true,
                            );
                        }
                    }
                }
                Visual::Winded => {
                    if let Some(s) = source {
                        // Three stars circling over its head while the punish window lasts.
                        let height = s.centre + (s.centre - s.feet[1]).max(0.3) + 0.25;
                        for i in 0..3 {
                            let a = age * 4. + f64::from(i) / 3. * TAU;
                            add(
                                &format!("winded-{i}"),
                                Primitive::Box([0.1, 0.1, 0.1]),
                                WINDED_COLOUR,
                                [
                                    s.feet[0] + a.sin() * 0.35,
                                    height + 0.05 * (age * 9. + f64::from(i)).sin(),
                                    s.feet[2] + a.cos() * 0.35,
                                ],
                                qa(1, a),
                                0.9,
                                true,
                            );
                        }
                    }
                }
                Visual::Bubble => {
                    if let Some(s) = source {
                        add(
                            "bubble",
                            Primitive::Ball(1.25 * (1. + 0.03 * (age * 3.).sin())),
                            color,
                            [s.feet[0], s.centre, s.feet[2]],
                            IQ,
                            0.28,
                            false,
                        );
                    }
                }
                Visual::Shards => {
                    if let Some(g) = e.ground {
                        let scatter = |i: f64, salt: f64| {
                            let v = (i * 127.1 + salt * 311.7).sin() * 43758.5453;
                            v - v.floor()
                        };
                        for i in 0..12 {
                            let j = f64::from(i);
                            let a = scatter(j, 1.) * TAU;
                            let radius = scatter(j, 2.).sqrt() * 6.;
                            let fall = (age * (0.9 + scatter(j, 3.) * 0.7) + scatter(j, 4.)) % 1.;
                            add(
                                &format!("shard-{i}"),
                                Primitive::Box([0.09, 0.6, 0.09]),
                                color,
                                [
                                    g[0] + a.sin() * radius,
                                    g[1] + 6.5 - fall * 6.4,
                                    g[2] + a.cos() * radius,
                                ],
                                IQ,
                                0.85,
                                false,
                            );
                        }
                    }
                }
                Visual::Cone => {
                    if let Some(s) = source {
                        let reach = CONE_METRES * (1. - (1. - t) * (1. - t));
                        for i in 0..7 {
                            let a =
                                s.yaw - CONE_HALF_ANGLE + CONE_HALF_ANGLE * 2. * f64::from(i) / 6.;
                            for k in 0..4 {
                                let d = reach * (f64::from(k) + 1.) / 4.;
                                add(
                                    &format!("cone-{i}-{k}"),
                                    Primitive::Box([0.22 + d * 0.06, 0.12, 0.22 + d * 0.06]),
                                    if k == 3 { 0xffffff } else { color },
                                    [
                                        s.feet[0] + a.sin() * d,
                                        s.centre + 0.2 - d * 0.04,
                                        s.feet[2] + a.cos() * d,
                                    ],
                                    qa(1, a),
                                    (0.85 * (1. - t)) as f32,
                                    true,
                                );
                            }
                        }
                    }
                }
                Visual::Beam => {
                    if let Some(s) = source {
                        // From the staff's head (#612) as far as its farthest victim, or its
                        // full reach.
                        let o = s.spell();
                        let length = e
                            .chain
                            .first()
                            .and_then(|v| anchors.get(v))
                            .map_or(BEAM_METRES, |v| (v.feet[0] - o[0]).hypot(v.feet[2] - o[2]));
                        if let Some(kit) = kit.as_deref_mut() {
                            kit.push(KitEffects::beam(e.id, o, s.yaw, length, rgb(color), now));
                            continue;
                        }
                        let flicker = 0.85 + 0.15 * (age * 40.).sin();
                        for k in 0..10 {
                            let d = length * (f64::from(k) + 0.5) / 10.;
                            add(
                                &format!("beam-{k}"),
                                Primitive::Box([
                                    0.14 * flicker,
                                    0.14 * flicker,
                                    length / 10. + 0.05,
                                ]),
                                if k % 3 == 0 { 0xffffff } else { color },
                                [o[0] + s.yaw.sin() * d, o[1], o[2] + s.yaw.cos() * d],
                                qa(1, s.yaw),
                                0.9,
                                true,
                            );
                        }
                    }
                }
                Visual::Chain => {
                    if let Some(s) = source {
                        let mut from = s.spell();
                        for (j, victim) in e.chain.iter().enumerate() {
                            let Some(v) = anchors.get(victim) else {
                                continue;
                            };
                            let to = [v.feet[0], v.centre, v.feet[2]];
                            let yaw = (to[0] - from[0]).atan2(to[2] - from[2]);
                            for k in 0..8 {
                                let u = (f64::from(k) + 0.5) / 8.;
                                let jitter = ((f64::from(k) * 1.7 + age * 30.).sin()) * 0.25;
                                add(
                                    &format!("chain-{j}-{k}"),
                                    Primitive::Box([0.1, 0.1, 0.5]),
                                    if k % 2 == 0 { 0xffffff } else { color },
                                    [
                                        lerp(from[0], to[0], u) + yaw.cos() * jitter,
                                        lerp(from[1], to[1], u) + jitter * 0.5,
                                        lerp(from[2], to[2], u) - yaw.sin() * jitter,
                                    ],
                                    qa(1, yaw),
                                    (0.95 * (1. - t)) as f32,
                                    true,
                                );
                            }
                            from = to;
                        }
                    }
                }
                Visual::Condition(condition) => {
                    if let Some(v) = target {
                        // Full when applied, it wanes toward the aura's end (#956); its end fades
                        // or sinks once the zone lifts it.
                        let held = e.duration.unwrap_or(age).max(0.001);
                        let end = ((held - age) / CONDITION_END_SECONDS).clamp(0., 1.);
                        let wane = 1. - (1. - CONDITION_WANE) * (age / held).clamp(0., 1.);
                        let strength = wane * end;
                        // The bundle's root or freeze holds its loop, then plays its end: a lift
                        // leaves exactly its length, up to rounding.
                        if condition.roots()
                            && let Some(kit) = kit.as_deref_mut()
                        {
                            let left = held - age;
                            let ended = (left - CONDITION_END_SECONDS < 1e-9)
                                .then_some((CONDITION_END_SECONDS - left).max(0.));
                            kit.push(KitEffects::hold(
                                e.id,
                                condition == Condition::Frost,
                                v.feet,
                                v.yaw,
                                age,
                                ended,
                            ));
                            continue;
                        }
                        match condition {
                            Condition::Corruption => {
                                // A dark shroud at the feet; violet and black wisps spiral up off it.
                                add(
                                    "shroud",
                                    Primitive::Box([0.7, 0.02, 0.7]),
                                    CORRUPTION_CORE,
                                    [v.feet[0], v.feet[1] + 0.03, v.feet[2]],
                                    qa(1, PI / 4. + age * 0.4),
                                    (0.5 * strength) as f32,
                                    true,
                                );
                                for i in 0..4 {
                                    let j = f64::from(i);
                                    let rise = (age * 0.6 + j / 4.) % 1.;
                                    let a = j / 4. * TAU + age * 1.2 + rise * 2.;
                                    let radius = 0.38 * (1. - 0.5 * rise);
                                    add(
                                        &format!("wisp-{i}"),
                                        Primitive::Ball(0.16 * (1. - 0.6 * rise)),
                                        if i % 2 == 0 {
                                            CORRUPTION_COLOUR
                                        } else {
                                            CORRUPTION_CORE
                                        },
                                        [
                                            v.feet[0] + a.sin() * radius,
                                            v.feet[1] + 0.3 + rise * 2.,
                                            v.feet[2] + a.cos() * radius,
                                        ],
                                        IQ,
                                        (0.85 * strength * (1. - 0.7 * rise)) as f32,
                                        true,
                                    );
                                }
                            }
                            Condition::Poison => {
                                // Green droplets run off the body into a sickly pool at its feet.
                                add(
                                    "pool",
                                    Primitive::Box([0.55, 0.02, 0.55]),
                                    POISON_POOL,
                                    [v.feet[0], v.feet[1] + 0.03, v.feet[2]],
                                    qa(1, PI / 4.),
                                    (0.6 * strength) as f32,
                                    true,
                                );
                                let top = v.centre + 0.35;
                                for i in 0..5 {
                                    let j = f64::from(i);
                                    let fall = (age * 1.4 + j * 0.37) % 1.;
                                    let a = j / 5. * TAU + 0.6;
                                    add(
                                        &format!("drip-{i}"),
                                        Primitive::Ball(0.075),
                                        POISON_COLOUR,
                                        [
                                            v.feet[0] + a.sin() * 0.3,
                                            top - fall * (top - v.feet[1]),
                                            v.feet[2] + a.cos() * 0.3,
                                        ],
                                        IQ,
                                        (0.9 * strength) as f32,
                                        true,
                                    );
                                }
                            }
                            Condition::Roots => {
                                // Six vines grow out of the ground around the victim's feet and
                                // coil inward, hold while the root lasts, then sink back as it ends.
                                let grow = (age / ROOTS_GROW_SECONDS).min(1.) * end;
                                for i in 0..6 {
                                    let a = f64::from(i) / 6. * TAU + age * 0.75;
                                    for k in 0..4 {
                                        let h = f64::from(k) / 4.;
                                        if h > grow {
                                            break;
                                        }
                                        let radius = 0.55 - 0.25 * h;
                                        let turn = a + h * 1.6;
                                        add(
                                            &format!("vine-{i}-{k}"),
                                            Primitive::Box([0.09, 0.32, 0.09]),
                                            if k == 3 { 0x7fd65a } else { ROOTS_COLOUR },
                                            [
                                                v.feet[0] + turn.sin() * radius,
                                                v.feet[1] + 0.16 + h * 1.1,
                                                v.feet[2] + turn.cos() * radius,
                                            ],
                                            qa(1, turn),
                                            (0.55 + 0.45 * wane) as f32,
                                            false,
                                        );
                                    }
                                }
                            }
                            Condition::Frost => {
                                // Seven ice spikes lean out of a frost disc around the victim's
                                // feet: they snap up, glint while the root holds, thin toward its
                                // end and sink once it breaks.
                                let rise = (age * 8.).min(1.) * end;
                                let opacity = (0.8 * strength.max(0.25 * end)) as f32;
                                add(
                                    "frost",
                                    Primitive::Box([0.62, 0.025, 0.62]),
                                    0xd8f4ff,
                                    [v.feet[0], v.feet[1] + 0.03, v.feet[2]],
                                    qa(1, PI / 4.),
                                    opacity * 0.8,
                                    true,
                                );
                                for i in 0..7 {
                                    let a = f64::from(i) / 7. * TAU;
                                    let height = 0.45 + 0.2 * f64::from(i % 3);
                                    let glint = 0.5 + 0.5 * (age * 3. + f64::from(i)).sin();
                                    add(
                                        &format!("ice-{i}"),
                                        Primitive::Box([0.08, height, 0.08]),
                                        if glint > 0.85 { 0xffffff } else { FROST_COLOUR },
                                        [
                                            v.feet[0] + a.sin() * 0.42,
                                            v.feet[1] + height * (rise - 0.5),
                                            v.feet[2] + a.cos() * 0.42,
                                        ],
                                        qm(qa(1, a), qa(0, 0.3)),
                                        opacity,
                                        false,
                                    );
                                }
                            }
                        }
                    }
                }
                Visual::Quarry => {
                    if let Some(v) = target {
                        // Four leaf-green fangs round the quarry's feet point in at it and turn
                        // slowly, fading once the minions' swings stop.
                        let left = e.duration.unwrap_or(age) - age;
                        let opacity = (0.85 * (left / 0.5).clamp(0., 1.)) as f32;
                        for i in 0..4 {
                            let a = f64::from(i) / 4. * TAU + age * 0.6;
                            add(
                                &format!("quarry-{i}"),
                                Primitive::Box([0.12, 0.05, 0.34]),
                                QUARRY_COLOUR,
                                [
                                    v.feet[0] + a.sin() * 0.85,
                                    v.feet[1] + 0.07,
                                    v.feet[2] + a.cos() * 0.85,
                                ],
                                qa(1, a),
                                opacity,
                                true,
                            );
                        }
                    }
                }
                Visual::Threatened => {
                    if let Some(s) = source {
                        // A red ring flares tight round the hit minion and fades.
                        let radius = 0.5 + 0.25 * t;
                        for i in 0..12 {
                            let a = f64::from(i) / 12. * TAU;
                            add(
                                &format!("threat-{i}"),
                                Primitive::Box([0.26, 0.05, 0.08]),
                                THREATENED_COLOUR,
                                [
                                    s.feet[0] + a.sin() * radius,
                                    s.feet[1] + 0.07,
                                    s.feet[2] + a.cos() * radius,
                                ],
                                qa(1, a + PI / 2.),
                                (0.9 * (1. - t)) as f32,
                                true,
                            );
                        }
                    }
                }
                Visual::Drain => {
                    if let (Some(s), Some(v)) = (source, target) {
                        // Motes stream from the victim back into the caster's hands.
                        let from = [v.feet[0], v.centre, v.feet[2]];
                        let to = s.spell();
                        for k in 0..10 {
                            let u = (f64::from(k) / 10. + age * 0.8) % 1.;
                            let sway = (u * PI * 3. + age * 6.).sin() * 0.18;
                            add(
                                &format!("drain-{k}"),
                                Primitive::Ball(0.07 + 0.04 * (1. - u)),
                                if k % 3 == 0 { 0x8a4dff } else { color },
                                [
                                    lerp(from[0], to[0], u) + sway,
                                    lerp(from[1], to[1], u) + (PI * u).sin() * 0.35,
                                    lerp(from[2], to[2], u) - sway,
                                ],
                                IQ,
                                0.9,
                                true,
                            );
                        }
                    }
                }
                Visual::Swing => {
                    if let Some(s) = source {
                        let sweep = PI * 0.9;
                        for i in 0..6 {
                            let a = s.yaw + sweep / 2. - sweep * t * (f64::from(6 - i) / 6.);
                            add(
                                &format!("arc-{i}"),
                                Primitive::Box([0.7, 0.06, 0.16]),
                                if i == 0 { 0xffffff } else { color },
                                [
                                    s.feet[0] + a.sin() * 1.5,
                                    s.centre + 0.25,
                                    s.feet[2] + a.cos() * 1.5,
                                ],
                                qa(1, a + PI / 2.),
                                0.75,
                                false,
                            );
                        }
                    }
                }
                // Where the blade met the body (#1817): a flash, a bright streak along the cut and
                // sparks flying on along it.
                Visual::Contact { landed } => {
                    if let Some(d) = target {
                        let point = landed.shown([d.feet[0], d.centre, d.feet[2]]);
                        let cut = landed.cut();
                        let along = super::sword::between([0., 0., 1.], cut);
                        let fade = (1. - t) as f32;
                        add(
                            "contact-flash",
                            Primitive::Ball(0.05 + 0.14 * t),
                            0xfff4d6,
                            point,
                            IQ,
                            0.95 * fade,
                            true,
                        );
                        add(
                            "contact-streak",
                            Primitive::Box([0.02, 0.02, 0.42 * (1. - 0.4 * t)]),
                            0xffffff,
                            point,
                            along,
                            fade,
                            true,
                        );
                        for i in 0..5 {
                            let spread = f64::from(i) - 2.;
                            let reach = 0.08 + 0.5 * t;
                            add(
                                &format!("contact-spark-{i}"),
                                Primitive::Box([0.02, 0.02, 0.1]),
                                0xffd36b,
                                [
                                    point[0] + cut[0] * reach + spread * 0.03,
                                    point[1] + cut[1] * reach + spread.abs() * 0.02,
                                    point[2] + cut[2] * reach - spread * 0.03,
                                ],
                                along,
                                0.9 * fade,
                                true,
                            );
                        }
                    }
                }
                Visual::Impact { critical } => {
                    if let Some(d) = target {
                        let glow = if critical { 0xffe6a3 } else { 0xffb376 };
                        let fade = (0.85 * (1. - t)) as f32;
                        add(
                            "flash",
                            Primitive::Ball(0.08 + 0.2 * t),
                            glow,
                            [d.feet[0], d.centre, d.feet[2]],
                            IQ,
                            fade,
                            true,
                        );
                        for i in 0..6 {
                            let a = f64::from(i) / 6. * TAU;
                            let radius = 0.12 + 0.85 * t;
                            add(
                                &format!("spark-{i}"),
                                Primitive::Box([0.06, 0.06, 0.18]),
                                glow,
                                [
                                    d.feet[0] + a.cos() * radius,
                                    d.centre + a.sin() * radius,
                                    d.feet[2] + (a * 2.).sin() * radius * 0.3,
                                ],
                                qa(1, a),
                                (0.9 * (1. - t)) as f32,
                                true,
                            );
                        }
                    }
                }
                Visual::Sweep { aim, hit } => {
                    // A timed swing draws its own trail as its blade passes (#679, #1802); a hit
                    // marks where it landed from the zone's contact (#1817).
                    let timed = self
                        .timed
                        .get(&e.source)
                        .is_some_and(|&until| e.start <= until);
                    if let Some(s) = source.filter(|_| !timed) {
                        // The measured slash the zone traced for the aim (#1802), at its clip's own
                        // height: the trail is the sweep is the hit.
                        let trace = super::sword::striking(aim);
                        let placed = super::sword::placed(
                            &trace,
                            s.feet,
                            facing(s.yaw),
                            mmorpg_core::DIRECTED_PITCH,
                        );
                        let tint = if hit { 0xffd36b } else { 0x9fb4c8 };
                        trails.push(slash_draw(
                            &prefix,
                            super::sword::ribbon(&placed, 0..usize::MAX),
                            tint,
                            (0.6 * (1. - t)) as f32,
                        ));
                    }
                }
                Visual::Slash {
                    family,
                    variant,
                    contact,
                    aim,
                } => {
                    if let Some(s) = source {
                        let trace = mmorpg_core::trace::strike_trace(family, variant);
                        if let Some(trail) = super::sword::trail(
                            &prefix,
                            &trace,
                            (
                                s.feet,
                                facing(s.yaw),
                                aim.unwrap_or_else(|| pitch_units(s.strike_pitch.unwrap_or(0.))),
                            ),
                            e.start + contact,
                            now,
                            0xe6efff,
                        ) {
                            trails.push(trail);
                        }
                    }
                }
                Visual::Guard { lane, state } => {
                    if let Some(s) = source {
                        // The shield covers the front and the shield (left) side: it sits 30° toward it.
                        let a = s.yaw + GUARD_SIDE;
                        let (tint, opacity) = match state {
                            GuardState::Protecting => (0x9cc8ff, 0.55),
                            GuardState::Broken => (0xff6a4d, 0.25),
                            GuardState::Suspended => (0x9fb4c8, 0.25),
                        };
                        add(
                            "shield",
                            Primitive::Box([0.62, 0.5, 0.07]),
                            tint,
                            [
                                s.feet[0] + a.sin() * 0.55,
                                s.feet[1] + lane_height(lane),
                                s.feet[2] + a.cos() * 0.55,
                            ],
                            qa(1, a),
                            opacity,
                            true,
                        );
                    }
                }
                Visual::MutualImpact => {
                    if let (Some(s), Some(d)) = (source, target) {
                        add(
                            "mutual",
                            Primitive::Ball(0.15 + 0.45 * t),
                            0xffd9f0,
                            [
                                f64::midpoint(s.feet[0], d.feet[0]),
                                f64::midpoint(s.centre, d.centre),
                                f64::midpoint(s.feet[2], d.feet[2]),
                            ],
                            IQ,
                            (0.9 * (1. - t)) as f32,
                            true,
                        );
                    }
                }
                Visual::Block { lane, broken } => {
                    if let (Some(s), Some(d)) = (source, target) {
                        let a = (d.feet[0] - s.feet[0]).atan2(d.feet[2] - s.feet[2]);
                        // A block flashes and holds; a broken guard flares red and drops away.
                        let drop = if broken { 0.5 * t * t } else { 0. };
                        add(
                            "plate",
                            Primitive::Box([0.7 + 0.25 * t, 0.55 + 0.2 * t, 0.06]),
                            if broken { 0xff5a3c } else { 0xe8f3ff },
                            [
                                s.feet[0] + a.sin() * 0.7,
                                s.feet[1] + lane_height(lane) - drop,
                                s.feet[2] + a.cos() * 0.7,
                            ],
                            qa(1, a),
                            (0.9 * (1. - t)) as f32,
                            true,
                        );
                    }
                }
            }
        }
        out.extend(trails);
        // The sandbox keeps every landed blow's contact on its target (#1817): a dot in its struck
        // part's colour and a short line along the cut.
        for (index, kept) in self.kept.iter().enumerate() {
            let Some(d) = anchors.get(&kept.target) else {
                continue;
            };
            let point = kept.landed.shown([d.feet[0], d.centre, d.feet[2]]);
            let along = super::sword::between([0., 0., 1.], kept.landed.cut());
            let colour = part_colour(kept.part);
            for (suffix, shape, q) in [
                ("dot", Primitive::Ball(0.06), IQ),
                ("cut", Primitive::Box([0.025, 0.025, 0.36]), along),
            ] {
                let mut draw = r.primitive(
                    format!("fx-hit-{index}-{suffix}"),
                    shape,
                    colour,
                    Frame { p: point, q },
                );
                draw.material.unlit = true;
                out.push(draw);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{
        CreatureId, EntityFlags, EntityKind, EntitySnapshot, ZoneId, ZoneSimulation,
    };
    use mmorpg_greyhaven::greyhaven_vale;
    use std::sync::LazyLock;

    const BRUTE: EntityRef = EntityRef::Creature(CreatureId::new(4));
    const OVERHEAD_SMASH: u32 = 25;

    /// One real projection with a creature in view, the fields each case sets changed.
    static BASE: LazyLock<ZoneSnapshot> = LazyLock::new(|| {
        let mut zone =
            ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
        zone.add_player(1).unwrap();
        zone.advance_tick().unwrap();
        let mut s = zone.snapshot_for_player(1).unwrap();
        s.entities.push(EntitySnapshot {
            kind: EntityKind::Creature,
            id: 4,
            appearance: 15,
            position: [0, 0, 0],
            velocity: [0; 3],
            facing: 0,
            level: 4,
            health_percent: 100,
            flags: EntityFlags::default(),
        });
        s
    });

    fn projection(tick: u64, events: Vec<ZoneEvent>) -> ZoneSnapshot {
        let mut s = BASE.clone();
        s.tick = tick;
        s.events = events;
        s
    }

    /// The footprint draws of `effects` at `now`, by kind: the edge's and the fill's.
    fn footprint(effects: &mut Effects, now: f64) -> (usize, usize) {
        let anchors = BTreeMap::from([(
            BRUTE,
            Anchor {
                feet: [0., 0., 0.],
                centre: 1.,
                yaw: 0.,
                channel: None,
                strike_pitch: None,
            },
        )]);
        let draws = effects.nodes(&mut Resources::default(), now, &anchors, None);
        let count = |part: &str| draws.iter().filter(|d| d.id.contains(part)).count();
        (count("-danger-"), count("-fill-"))
    }

    fn push(effects: &mut Effects, s: &ZoneSnapshot, now: f64) {
        effects.push(s, now, &BTreeMap::new(), &[], |_| None, [None, None]);
    }

    #[test]
    fn confirmed_basic_trail_keeps_the_predicted_start_and_denials_remove_it() {
        let mut effects = Effects::default();
        let source = EntityRef::Player(1);
        push(&mut effects, &projection(10, vec![]), 0.);
        let event = ZoneEvent::StrikeBegan {
            source,
            family: mmorpg_core::WeaponFamily::Sword,
            variant: mmorpg_core::StrikeVariant::First,
            contact: 12,
            aim: Some(0),
        };
        effects.predict_slash(event, 0.1);
        let id = effects.provisional_slash.unwrap().0;
        effects.push(
            &projection(11, vec![event]),
            0.25,
            &BTreeMap::new(),
            &[],
            |_| None,
            [Some(0), None],
        );
        let trails: Vec<_> = effects
            .effects
            .iter()
            .filter(|effect| matches!(effect.visual, Visual::Slash { .. }))
            .collect();
        assert_eq!(trails.len(), 1);
        assert_eq!(trails[0].id, id);
        assert!((trails[0].start - 0.1).abs() < 1e-9);
        assert!((effects.actions[&source].start - 0.1).abs() < 1e-9);
        effects.clear_provisional_slash();
        assert!(effects.effects.iter().any(|effect| effect.id == id));

        effects.predict_slash(event, 0.3);
        let denied = effects.provisional_slash.unwrap().0;
        effects.clear_provisional_slash();
        assert!(!effects.effects.iter().any(|effect| effect.id == denied));
        assert!(!effects.actions.contains_key(&source));
    }

    #[test]
    fn predicted_contact_is_replaced_once_and_only_confirmed_hits_are_kept() {
        let mut effects = Effects::default();
        let source = EntityRef::Player(1);
        push(&mut effects, &projection(10, vec![]), 0.);
        effects.keep_hits(true);
        let guess = super::super::combat_marks::Landed {
            offset: [15, 20, 0],
            yaw: 10,
            rise: 0,
        };
        effects.predict_contact(source, BRUTE, guess, 0.1);
        assert!(effects.kept_hits().is_empty());
        let actual = super::super::combat_marks::Landed {
            offset: [10, 30, 5],
            ..guess
        };
        let confirmed = projection(
            11,
            vec![
                ZoneEvent::DamageDealt {
                    source,
                    target: BRUTE,
                    amount: 5,
                    critical: false,
                },
                ZoneEvent::StrikeContact {
                    source,
                    target: BRUTE,
                    offset: actual.offset,
                    part: mmorpg_core::hurt::BodyPart::Arm,
                    yaw: actual.yaw,
                    rise: actual.rise,
                },
            ],
        );
        effects.push(
            &confirmed,
            0.2,
            &BTreeMap::new(),
            &[],
            |_| None,
            [None, Some(0)],
        );
        let contacts: Vec<_> = effects
            .effects
            .iter()
            .filter(|effect| matches!(effect.visual, Visual::Contact { .. }))
            .collect();
        assert_eq!(contacts.len(), 1);
        assert!(contacts[0].visual == (Visual::Contact { landed: actual }));
        assert!((contacts[0].start - 0.1).abs() < 1e-9);
        assert_eq!(effects.kept_hits().len(), 1);
        effects.clear_provisional_contact();
        assert_eq!(effects.kept_hits()[0].3, actual.offset);
        effects.predict_contact(source, BRUTE, guess, 0.3);
        effects.clear_provisional_contact();
        assert_eq!(effects.kept_hits().len(), 1);
        assert_eq!(
            effects
                .effects
                .iter()
                .filter(|effect| matches!(effect.visual, Visual::Contact { .. }))
                .count(),
            1
        );
    }

    #[test]
    fn replay_history_replaces_marks_without_replaying_flashes() {
        let mut effects = Effects::default();
        effects.keep_hits(true);
        push(&mut effects, &projection(10, vec![]), 0.);
        let contact = |offset| ZoneEvent::StrikeContact {
            source: EntityRef::Player(1),
            target: BRUTE,
            offset,
            part: mmorpg_core::hurt::BodyPart::Arm,
            yaw: 0,
            rise: 0,
        };
        let first = contact([10, 0, 0]);
        let second = contact([20, 0, 0]);
        effects.replace_hit_marks(&[first, second]);
        assert_eq!(effects.kept_hits().len(), 2);
        assert!(effects.effects.is_empty());
        // Re-seeking does not accumulate duplicate marks; rewinding removes future marks.
        effects.replace_hit_marks(&[first, second]);
        assert_eq!(effects.kept_hits().len(), 2);
        effects.replace_hit_marks(&[first]);
        assert_eq!(effects.kept_hits()[0].3, [10, 0, 0]);
        assert_eq!(effects.kept_hits().len(), 1);
        effects.keep_hits(false);
        effects.replace_hit_marks(&[first]);
        assert!(effects.kept_hits().is_empty());
    }

    #[test]
    fn every_creature_special_shows_its_catalog_footprint() {
        assert_eq!(Footprint::of(18), Some(Footprint::Ring { radius: 3.5 }));
        assert_eq!(Footprint::of(24), Some(Footprint::Ring { radius: 4. }));
        assert_eq!(
            Footprint::of(OVERHEAD_SMASH),
            Some(Footprint::Arc {
                range: 3.5,
                half_angle: 50_f64.to_radians(),
            })
        );
        assert_eq!(Footprint::of(47), Some(Footprint::Ring { radius: 4.5 }));
        assert_eq!(Footprint::of(48), Some(Footprint::Ring { radius: 7. }));
        // A class spell is no creature special.
        assert_eq!(Footprint::of(FROST_NOVA), None);
        // The smash's arc lies ahead of its facing, within its reach and half angle.
        let arc = Footprint::of(OVERHEAD_SMASH).unwrap();
        for (at, _) in arc.edge([0., 0., 0.], 0., 1., 0.5) {
            let reach = at[0].hypot(at[2]);
            assert!(reach <= 3.5 + 1e-9 && at[2] >= 0., "{at:?}");
            assert!(at[0].atan2(at[2]).abs() <= 50_f64.to_radians() + 1e-9);
        }
    }

    #[test]
    fn a_footprint_fills_over_the_wind_up_and_ends_on_an_interrupt() {
        let mut effects = Effects::default();
        let started = ZoneEvent::CastStarted {
            source: BRUTE,
            target: None,
            ability: AbilityId::new(OVERHEAD_SMASH),
            ticks: 120,
        };
        push(&mut effects, &projection(10, vec![started]), 0.);
        let (edge, fill) = footprint(&mut effects, 0.1);
        assert!(edge > 10 && fill > 0, "{edge} edge, {fill} fill");
        // Later projections without events keep it through the wind-up.
        push(&mut effects, &projection(11, vec![]), 1.);
        assert!(
            footprint(&mut effects, 1.).0 > 0,
            "held through the wind-up"
        );
        let interrupted = ZoneEvent::Interrupted {
            source: None,
            target: BRUTE,
            ability: AbilityId::new(OVERHEAD_SMASH),
        };
        push(&mut effects, &projection(12, vec![interrupted]), 1.1);
        assert_eq!(
            footprint(&mut effects, 1.1),
            (0, 0),
            "an interrupt takes it away"
        );
    }
}
