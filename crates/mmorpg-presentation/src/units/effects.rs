//! Spell visuals, observed from authoritative projections.
//!
//! An effect starts from a projection event (or from the viewer's own cast, aura or guard
//! state), lives for a fixed time or while its cast, aura or guard lasts, and expires on its own.
//! [`Effects::paint`] draws them (`effects/paint.rs`); what happens once is
//! [`super::spell_fx`]'s. Nothing here feeds back into the zone.
mod paint;

use super::{kit::*, spell_fx::Area};
use crate::{Draw, colour::rgb, geometry::V};
use mmorpg_core::{
    AbilityEffect, AbilityId, AbilityUser, AuraKind, CreatureAttack, CreatureFamily, EntityRef,
    PlayerClass, StrikeAim, StrikeHeight, TICK_HZ, ZoneEvent, ZoneSnapshot, ability::ids,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::TAU,
};

#[derive(Clone, Copy, PartialEq)]
enum Visual {
    /// A glob or a hook the zone resolves without a projectile of its own.
    Thrown,
    /// The viewer's absorb ward.
    Bubble,
    Shards,
    Swing,
    /// Lightning Beam (#292): held along the caster's facing while it channels.
    Beam,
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

    /// The ground it strikes for a caster facing `yaw`.
    fn area(self, yaw: f64) -> Area {
        match self {
            Self::Ring { radius } => Area::Ring { radius },
            Self::Arc { range, half_angle } => Area::Arc {
                yaw,
                range,
                half_angle,
            },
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
    /// Its age when it was drawn last; `None` before its first frame.
    seen: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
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
    /// or else before its chest.
    #[must_use]
    pub fn spell(&self) -> V {
        self.channel.unwrap_or([
            self.feet[0] + self.yaw.sin() * 0.45,
            self.centre + 0.35,
            self.feet[2] + self.yaw.cos() * 0.45,
        ])
    }
}

/// A cast under way.
#[derive(Clone, Copy)]
struct Cast {
    start: f64,
    duration: f64,
    ability: u32,
    /// The viewer's own projected cast, which stays past its clock.
    projected: bool,
}

const MAX_EFFECTS: usize = 24;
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
/// A timed landing strike's dust burst (#928).
const REWARD_BURST_SECONDS: f64 = 0.45;
const DANGER_BURST_SECONDS: f64 = 0.35;
/// Every condition plays its end this long once the zone lifts it, early or on time (#956), the
/// length of the root and freeze art's end clips.
const CONDITION_END_SECONDS: f64 = 0.35;
/// A quarry mark outlasts the minions' last swing at it by this long; a minion's threat
/// pulse its last hit (#934).
const QUARRY_SECONDS: f64 = 3.;
const THREATENED_SECONDS: f64 = 1.;
#[derive(Default)]
pub struct Effects {
    effects: Vec<Effect>,
    next: u64,
    casts: BTreeMap<EntityRef, Cast>,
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
    /// ID and source of the basic trail that accompanied a provisional clip.
    provisional_slash: Option<(u64, EntityRef)>,
    /// Each foe's heavy blow winding up (#1916): its ring's middle and radius, and how far.
    rings: BTreeMap<EntityRef, FoeRing>,
    /// Until when each unit's timed swing (#679) draws its own trail.
    timed: BTreeMap<EntityRef, f64>,
}

/// A heavy blow's ring on the ground while it winds up (#1916), metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoeRing {
    pub centre: V,
    pub radius: f64,
    /// How far the blow has wound up, 0 to 1.
    pub fill: f64,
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

/// Whether each ability is cast or performed with the body, and the visual this module draws of
/// it: what flies, bursts or rises once is [`super::spell_fx`]'s.
fn presentation(id: u32) -> (bool, Option<Visual>) {
    match id {
        1 | 4 | 30 | 31 => (true, Some(Visual::Swing)),
        3 | 8 | 33 => (false, None),
        13 | 52 => (true, Some(Visual::Thrown)),
        11 | 29 | 37 | 41 => (true, Some(Visual::Bubble)),
        12 => (true, Some(Visual::Shards)),
        22 | 36 => (true, Some(Visual::Beam)),
        23 => (true, Some(Visual::Chain)),
        28 => (true, Some(Visual::Drain)),
        2
        | 5..=7
        | 9
        | 10
        | 14
        | 15
        | 18
        | 21
        | 24
        | 26
        | 27
        | 32
        | 34
        | 35
        | 38..=40
        | 42..=46
        | 51
        | 53 => (true, None),
        _ => (false, None),
    }
}

/// How long a beast's wind-up flash lasts; a strong one longer.
const WINDUP_SECONDS: f64 = 0.35;
const STRONG_WINDUP_SECONDS: f64 = 0.6;

fn timed(visual: Visual) -> Option<f64> {
    match visual {
        Visual::Thrown => Some(0.4),
        Visual::Swing => Some(0.28),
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
            seen: None,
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
            self.provisional_slash = Some((self.next, source));
        }
    }

    pub(super) fn clear_provisional_slash(&mut self) {
        if let Some((id, _)) = self.provisional_slash.take() {
            self.effects.retain(|effect| effect.id != id);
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
            self.add(
                Visual::Shards,
                ids::BLIZZARD.get(),
                source,
                target,
                None,
                now,
            );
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
            self.add(
                Visual::Drain,
                ids::DRAIN_LIFE.get(),
                source,
                target,
                None,
                now,
            );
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
            self.spawn(s, now, anchors, matched);
            self.beasts(s, now, &family);
        }
        self.sync(s, now, anchors);
    }

    fn spawn(
        &mut self,
        s: &ZoneSnapshot,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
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
        self.casts.retain(|e, _| !gone(e));
        self.attacks.retain(|e, _| !gone(e));
        self.effects
            .retain(|e| !gone(&e.source) && e.target.is_none_or(|t| !gone(&t)));
        self.kept.retain(|kept| !gone(&kept.target));
        self.timed.retain(|unit, _| !gone(unit));
        for (index, event) in s.events.iter().enumerate() {
            match *event {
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
                        .is_some_and(|(_, actor)| actor == source)
                    {
                        if matched_start == Some(index) {
                            self.provisional_slash = None;
                            continue;
                        }
                        self.clear_provisional_slash();
                    }
                    self.begin_slash(source, family, variant, contact, aim, now);
                }
                ZoneEvent::CastStarted {
                    source,
                    target,
                    ability,
                    ticks,
                } => {
                    let id = ability.get();
                    if presentation(id).0 {
                        self.casts.insert(
                            source,
                            Cast {
                                start: now,
                                duration: f64::from(ticks) / f64::from(TICK_HZ),
                                ability: id,
                                projected: false,
                            },
                        );
                    }
                    if ability == ids::BLIZZARD {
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
                    if matches!(ability, ids::LIGHTNING_BEAM | ids::HOLY_BEAM) {
                        self.beam(id, source, now);
                    }
                    if ability == ids::DRAIN_LIFE {
                        self.drain(source, target, now);
                    }
                }
                ZoneEvent::AbilityUsed {
                    source,
                    target,
                    ability,
                } => {
                    let id = ability.get();
                    let (_, visual) = presentation(id);
                    if self.casts.get(&source).is_some_and(|c| c.ability == id) {
                        self.casts.remove(&source);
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
                ZoneEvent::Interrupted {
                    target, ability, ..
                } => {
                    let id = ability.get();
                    if self.casts.get(&target).is_some_and(|c| c.ability == id) {
                        self.casts.remove(&target);
                    }
                    if Footprint::of(id).is_some() {
                        self.end_danger(target);
                    }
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
            self.casts.remove(entity);
        }
    }

    /// Only the viewer's continuously projected cast, auras and guard reconstruct bound effects.
    fn sync(&mut self, s: &ZoneSnapshot, now: f64, anchors: &BTreeMap<EntityRef, Anchor>) {
        let viewer = EntityRef::Player(s.viewer_id);
        let cast = s.viewer.cast;
        match cast.filter(|c| !s.viewer.dead && presentation(c.ability.get()).0) {
            Some(c) => {
                self.casts.insert(
                    viewer,
                    Cast {
                        start: now - f64::from(c.elapsed) / f64::from(TICK_HZ),
                        duration: f64::from(c.total) / f64::from(TICK_HZ),
                        ability: c.ability.get(),
                        projected: true,
                    },
                );
            }
            None => {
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
                        a.ability,
                        ids::ARCANE_BARRIER | ids::BONE_SHIELD | ids::DIVINE_SHIELD | ids::BARKSKIN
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
                return casts
                    .get(&e.source)
                    .is_some_and(|c| c.ability == ids::BLIZZARD.get());
            }
            if e.visual == Visual::Beam {
                return casts.get(&e.source).is_some_and(|c| c.ability == e.ability);
            }
            if e.visual == Visual::Drain {
                return casts
                    .get(&e.source)
                    .is_some_and(|c| c.ability == ids::DRAIN_LIFE.get());
            }
            e.source == viewer && ward == Some(e.ability)
        });
        if cast.is_some_and(|c| c.channel && c.ability == ids::BLIZZARD) && !s.viewer.dead {
            self.shards(viewer, s.viewer.target, now, anchors);
        }
        if let Some(c) = cast
            && c.channel
            && matches!(c.ability, ids::LIGHTNING_BEAM | ids::HOLY_BEAM)
            && !s.viewer.dead
        {
            self.beam(c.ability.get(), viewer, now);
        }
        if cast.is_some_and(|c| c.channel && c.ability == ids::DRAIN_LIFE) && !s.viewer.dead {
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

    /// The foes' heavy blows winding up this frame: each ring's danger, and its landing once a
    /// wound-up one is gone.
    pub fn foe_rings(
        &mut self,
        stage: &mut super::spell_fx::Stage,
        rings: BTreeMap<EntityRef, FoeRing>,
        now: f64,
    ) {
        for ring in rings.values() {
            let site = stage.paint.site(ring.centre);
            let area = Area::Ring {
                radius: ring.radius,
            };
            stage.danger(site, area, ring.fill, now);
        }
        for (foe, ring) in std::mem::replace(&mut self.rings, rings) {
            if self.rings.contains_key(&foe) || ring.fill < 0.9 || self.dead.contains(&foe) {
                continue;
            }
            let burst = Visual::Danger {
                footprint: Footprint::Ring {
                    radius: ring.radius,
                },
                burst: true,
            };
            self.add(burst, 0, foe, None, Some(DANGER_BURST_SECONDS), now);
            if let Some(effect) = self.effects.last_mut() {
                effect.ground = Some(ring.centre);
            }
        }
    }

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

    /// How far the footprint `effects` marks at `now` reaches from the Brute at the origin;
    /// `None` when it marks none.
    fn footprint(effects: &mut Effects, now: f64) -> Option<f32> {
        static SCENERY: LazyLock<mmorpg_scenery::Scenery> =
            LazyLock::new(mmorpg_scenery::greyhaven_vale_scenery);
        // High over the vale, so the mark lies flat.
        let anchors = BTreeMap::from([(
            BRUTE,
            Anchor {
                feet: [0., 90., 0.],
                centre: 91.,
                yaw: 0.,
                channel: None,
                strike_pitch: None,
            },
        )]);
        let mut stage = crate::units::spell_fx::Stage::new(&SCENERY, false);
        effects.paint(&mut stage, &mut Resources::default(), now, &anchors, None);
        let (_, mesh, _) = stage.finish();
        let reach = mesh.positions.iter().map(|p| p[0].hypot(p[2]));
        reach.max_by(f32::total_cmp)
    }

    fn push(effects: &mut Effects, s: &ZoneSnapshot, now: f64) {
        effects.push(s, now, &BTreeMap::new(), |_| None, [None, None]);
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
        effects.clear_provisional_slash();
        assert!(effects.effects.iter().any(|effect| effect.id == id));

        effects.predict_slash(event, 0.3);
        let denied = effects.provisional_slash.unwrap().0;
        effects.clear_provisional_slash();
        assert!(!effects.effects.iter().any(|effect| effect.id == denied));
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
        assert!(effects.kept.is_empty());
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
        effects.push(&confirmed, 0.2, &BTreeMap::new(), |_| None, [None, Some(0)]);
        let contacts: Vec<_> = effects
            .effects
            .iter()
            .filter(|effect| matches!(effect.visual, Visual::Contact { .. }))
            .collect();
        assert_eq!(contacts.len(), 1);
        assert!(contacts[0].visual == (Visual::Contact { landed: actual }));
        assert!((contacts[0].start - 0.1).abs() < 1e-9);
        assert_eq!(effects.kept.len(), 1);
        effects.clear_provisional_contact();
        assert_eq!(effects.kept[0].landed.offset, actual.offset);
        effects.predict_contact(source, BRUTE, guess, 0.3);
        effects.clear_provisional_contact();
        assert_eq!(effects.kept.len(), 1);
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
        assert_eq!(effects.kept.len(), 2);
        assert!(effects.effects.is_empty());
        // Re-seeking does not accumulate duplicate marks; rewinding removes future marks.
        effects.replace_hit_marks(&[first, second]);
        assert_eq!(effects.kept.len(), 2);
        effects.replace_hit_marks(&[first]);
        assert_eq!(effects.kept[0].landed.offset, [10, 0, 0]);
        assert_eq!(effects.kept.len(), 1);
        effects.keep_hits(false);
        effects.replace_hit_marks(&[first]);
        assert!(effects.kept.is_empty());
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
        assert_eq!(Footprint::of(ids::FROST_NOVA.get()), None);
        // The smash's arc lies ahead of its facing, within its reach and half angle.
        let arc = Footprint::of(OVERHEAD_SMASH).unwrap();
        for [x, z] in arc.area(0.).edge([0.; 3], 0.5) {
            assert!(x.hypot(z) <= 3.5 + 1e-9 && z >= 0., "{x} {z}");
            assert!(x.atan2(z).abs() <= 50_f64.to_radians() + 1e-9);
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
        // Its edge lies at the zone's reach, but for the thin outline outside it.
        let reach = footprint(&mut effects, 0.1).expect("a wind-up is marked");
        assert!((3.5..3.65).contains(&reach), "{reach} m");
        // Later projections without events keep it through the wind-up.
        push(&mut effects, &projection(11, vec![]), 1.);
        assert!(
            footprint(&mut effects, 1.).is_some(),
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
            None,
            "an interrupt takes it away"
        );
    }
}
