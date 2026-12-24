//! Fresh fights in a player's projection (#1945): what a client needs of each fighter and foe it
//! sees, and the client's side of the adapter.
//!
//! **State travels, poses do not.** A [`Figure`] beside a unit's record holds the part of its
//! [`sim_fight::Fighter`] or [`sim_fight::Foe`] its pose depends on, in whole steps, and nothing
//! an opponent should not know (recovery, a waiting press). [`skeletons`] rebuilds the body with
//! the functions the zone strikes with, where the client draws the unit. Any one projection is
//! enough: a lost one leaves nothing behind.
//!
//! **The viewer's own fighter is predicted.** [`OwnFight`] holds the rest of the viewer's state, so
//! [`crate::MovementPredictor`] continues its fighter from every projection with the commands
//! sent since, by the zone's own tick ([`ZoneSimulation::advance_fight`]). Its steering, moves,
//! bar and reticle answer at once and the zone's answer wins. What only the zone decides (a hit,
//! a shot that leaves, a leap) is never predicted.

use sim_fight::fighter::{Act, Body, Queued};
use sim_fight::figure::CHANNELS;
use sim_fight::foe::FoeAct;
use sim_fight::{Fighter, Foe, MoveRef, Stand};

use super::{
    FightAim, FightAimPreview, FightInput, FightSkeleton, FightView, FoeFrame, FoeSkeleton, HEIGHT,
    Slots, Sweep, arms_of, foe_samples, heading, in_metres, in_units, limb_samples, models_of,
};
use crate::prediction::PLAYER;
use crate::zone::PlayerState;
use crate::{
    AuraKind, ClassChoice, CreatureId, CreatureTemplateId, EntityKind, EntityRef, EntitySnapshot,
    EquipmentSlot, ItemId, MovementPredictor, PlayerId, ZoneContent, ZoneSimulation, ZoneSnapshot,
};

/// Steps a degree of a pose or a lean is sent in.
const DEGREE_STEPS: f32 = 64.0;
/// Steps a share from 0 to 1 is sent in.
const SHARE_STEPS: f32 = 255.0;

#[allow(clippy::cast_possible_truncation)]
fn degrees(value: f32) -> i16 {
    libm::roundf(value * DEGREE_STEPS) as i16
}

fn from_degrees(steps: i16) -> f32 {
    f32::from(steps) / DEGREE_STEPS
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn share(value: f32) -> u8 {
    libm::roundf(value.clamp(0.0, 1.0) * SHARE_STEPS) as u8
}

fn from_share(steps: u8) -> f32 {
    f32::from(steps) / SHARE_STEPS
}

/// A stride's phase as a share of its `cycle`, in 65 536 steps.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn phase(gait: f32, cycle: f32) -> u16 {
    let turns = gait / cycle;
    let part = turns - libm::floorf(turns);
    // A part that rounds up to a whole cycle is its start.
    (libm::roundf(part * 65_536.0) as u32 & 0xffff) as u16
}

fn from_phase(steps: u16, cycle: f32) -> f32 {
    f32::from(steps) / 65_536.0 * cycle
}

/// The pose a move began from, in steps: sent only while the move blends out of it.
pub type BlendPose = [i16; CHANNELS];

fn blend(tick: u16, from: Option<&sim_fight::figure::Channels>) -> Option<BlendPose> {
    from.filter(|_| f32::from(tick) < sim_fight::fighter::BLEND_TICKS)
        .map(|pose| pose.map(degrees))
}

/// The move a fighter is in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FigureAct {
    pub mv: MoveRef,
    pub tick: u16,
    /// How far the strike leans to follow the look.
    pub dip: i16,
    pub from: Option<BlendPose>,
}

/// What a fighter's body shows whoever watches it: its move and how far into it, and what its
/// legs, a roll, a stagger, a flinch or a fall do to its pose.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FighterFigure {
    /// The items in the main and the off hand: with the class of the unit's record they give its
    /// kit and the models it holds.
    pub hands: [Option<ItemId>; 2],
    pub act: Option<FigureAct>,
    /// Ticks its charge has been held.
    pub charge: u16,
    /// Its stride: the share of a full run, and the phase.
    pub moving: u8,
    pub gait: u16,
    pub air: bool,
    /// How far through a roll it is.
    pub rolling: Option<u8>,
    pub stunned: bool,
    /// Ticks left of a flinch.
    pub flinch: u8,
    /// Ticks since it died.
    pub fallen: Option<u16>,
}

impl FighterFigure {
    fn of(player: &PlayerState) -> Self {
        let fighter = &player.fight.fighter;
        let slots = player.equipment.slots();
        let hand = |slot: EquipmentSlot| slots[usize::from(slot.index())];
        Self {
            hands: [hand(EquipmentSlot::MainHand), hand(EquipmentSlot::OffHand)],
            act: fighter.act.as_ref().map(|act| FigureAct {
                mv: act.mv,
                tick: act.tick,
                dip: degrees(act.dip),
                from: blend(act.tick, act.from_pose.as_ref()),
            }),
            charge: fighter.charge,
            moving: share(fighter.body.moving),
            gait: phase(fighter.gait, core::f32::consts::TAU),
            air: fighter.body.air,
            rolling: fighter.body.rolling.map(share),
            stunned: fighter.body.stunned,
            flinch: fighter.flinch,
            fallen: (!fighter.alive).then_some(fighter.fallen),
        }
    }

    /// The fighter this shows: its pose is the zone's, and what is not shown is at rest.
    #[must_use]
    pub fn fighter(&self) -> Fighter {
        Fighter {
            alive: self.fallen.is_none(),
            act: self.act.map(|act| Act {
                mv: act.mv,
                tick: act.tick,
                from_pose: act.from.map(|pose| pose.map(from_degrees)),
                dip: from_degrees(act.dip),
                token: None,
                ground: None,
                struck: [0; sim_fight::fighter::MAX_CLEAVE],
                struck_count: 0,
            }),
            charge: self.charge,
            gait: from_phase(self.gait, core::f32::consts::TAU),
            flinch: self.flinch,
            fallen: self.fallen.unwrap_or(0),
            body: Body {
                air: self.air,
                moving: from_share(self.moving),
                rolling: self.rolling.map(from_share),
                stunned: self.stunned,
            },
            ..Fighter::default()
        }
    }

    fn slots(&self) -> Slots {
        let mut slots = [None; crate::EQUIPMENT_SLOTS];
        slots[usize::from(EquipmentSlot::MainHand.index())] = self.hands[0];
        slots[usize::from(EquipmentSlot::OffHand.index())] = self.hands[1];
        slots
    }

    /// The skeleton this shows on a body of `class` where `stand` puts it.
    fn skeleton(
        &self,
        content: &ZoneContent,
        class: Option<ClassChoice>,
        stand: &Stand,
    ) -> Option<FightSkeleton> {
        let rules = content.fight_rules()?;
        let slots = self.slots();
        let kit = rules.kit(arms_of(rules, &slots), class.map(|choice| choice.class));
        let fighter = self.fighter();
        let swept = fighter
            .cutting(&kit.kit)
            .map(|thick| Sweep::of(&limb_samples(&fighter, &kit.kit, stand), thick));
        let models = models_of(kit.arms, &slots);
        Some(FightSkeleton::of(kit, models, &fighter, stand, swept))
    }
}

/// The attack a foe is in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FoeFigureAct {
    /// Which of its foe's attacks.
    pub attack: u8,
    pub tick: u16,
    pub from: Option<BlendPose>,
    /// Where a heavy blow's ring lies, in units.
    pub ring: Option<[i32; 3]>,
}

/// What a foe's body shows whoever watches it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FoeFigure {
    pub act: Option<FoeFigureAct>,
    /// A beast's crouch and stretch.
    pub crouch: u8,
    pub lunge: u8,
    pub moving: u8,
    pub gait: u16,
    pub stunned: bool,
    pub flinch: u8,
    pub fallen: Option<u16>,
}

impl FoeFigure {
    fn of(kind: &sim_fight::FoeKind, foe: &Foe) -> Self {
        Self {
            act: foe.act.as_ref().map(|act| FoeFigureAct {
                attack: act.attack,
                tick: act.tick,
                from: blend(act.tick, act.from_pose.as_ref()),
                ring: act
                    .ring
                    .map(|ring| crate::physics::to_units(in_units(ring))),
            }),
            crouch: share(foe.crouch),
            lunge: share(foe.lunge),
            moving: share(foe.moving),
            gait: phase(foe.gait, kind.cycle()),
            stunned: foe.stunned,
            flinch: foe.flinch,
            fallen: (!foe.alive).then_some(foe.fallen),
        }
    }

    /// The foe this shows, of kind `kind`.
    #[must_use]
    pub fn foe(&self, kind: &sim_fight::FoeKind) -> Foe {
        #[allow(clippy::cast_precision_loss)]
        let metres = |point: [i32; 3]| in_metres(point.map(|axis| axis as f32));
        Foe {
            alive: self.fallen.is_none(),
            act: self.act.map(|act| FoeAct {
                attack: act.attack,
                tick: act.tick,
                from_pose: act.from.map(|pose| pose.map(from_degrees)),
                struck: None,
                ring: act.ring.map(metres),
            }),
            crouch: from_share(self.crouch),
            lunge: from_share(self.lunge),
            gait: from_phase(self.gait, kind.cycle()),
            moving: from_share(self.moving),
            flinch: self.flinch,
            stunned: self.stunned,
            fallen: self.fallen.unwrap_or(0),
        }
    }
}

/// What a unit's record shows of its fight.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Figure {
    /// A unit that fights on no skeleton.
    #[default]
    None,
    Fighter(FighterFigure),
    Foe(FoeFigure),
}

/// What the viewer's own fighter holds beyond its [`FighterFigure`]: the state its next press
/// depends on.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OwnFight {
    /// Where it looks.
    pub aim: Option<FightAim>,
    pub chain: u8,
    pub chain_window: u16,
    pub recovery: u16,
    pub lock: u16,
    pub opening: u16,
    pub ring: Option<u8>,
    pub queued: Option<OwnQueued>,
    pub basic_held: bool,
    pub basic_held_ticks: u16,
    pub run_ticks: u16,
    pub back_ticks: u16,
    pub roll: crate::Roll,
    /// A leap or another forced move carries it.
    pub carried: bool,
}

/// The press that waits for the move in progress.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnQueued {
    Basic,
    Release,
    /// A slot's use; the ground of a placed one is the zone's to know.
    Slot(u8),
    Roll,
}

impl OwnFight {
    fn of(player: &PlayerState, carried: bool) -> Self {
        let fighter = &player.fight.fighter;
        Self {
            aim: player.fight.aim,
            chain: fighter.chain,
            chain_window: fighter.chain_window,
            recovery: fighter.recovery,
            lock: fighter.lock,
            opening: fighter.opening,
            ring: fighter.ring,
            queued: fighter.queued.map(|queued| match queued {
                Queued::Basic => OwnQueued::Basic,
                Queued::Release => OwnQueued::Release,
                Queued::Slot { slot, .. } => OwnQueued::Slot(slot),
                Queued::Roll => OwnQueued::Roll,
            }),
            basic_held: fighter.basic_held,
            basic_held_ticks: fighter.basic_held_ticks,
            run_ticks: fighter.run_ticks,
            back_ticks: fighter.back_ticks,
            roll: player.roll,
            carried,
        }
    }

    /// The viewer's fighter: what it shows, with what it holds.
    fn fighter(&self, figure: &FighterFigure, kit: &sim_fight::Kit) -> Fighter {
        let placed = |slot: u8| {
            kit.slots
                .get(usize::from(slot))
                .is_none_or(|slot| slot.placed)
        };
        Fighter {
            chain: self.chain,
            chain_window: self.chain_window,
            recovery: self.recovery,
            lock: self.lock,
            opening: self.opening,
            ring: self.ring,
            queued: self.queued.and_then(|queued| match queued {
                OwnQueued::Basic => Some(Queued::Basic),
                OwnQueued::Release => Some(Queued::Release),
                OwnQueued::Roll => Some(Queued::Roll),
                // Without its ground a placed use cannot be predicted: the zone begins it.
                OwnQueued::Slot(slot) => {
                    (!placed(slot)).then_some(Queued::Slot { slot, ground: None })
                }
            }),
            basic_held: self.basic_held,
            basic_held_ticks: self.basic_held_ticks,
            run_ticks: self.run_ticks,
            back_ticks: self.back_ticks,
            ..figure.fighter()
        }
    }
}

/// The fresh fight a projection shows, where the zone plays by the fresh rules.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FightProjection {
    pub own: OwnFight,
    /// One per projected entity, in the entities' order, so a unit's fight is seen exactly where
    /// the unit is.
    pub figures: Vec<Figure>,
}

/// What a projection told of a predicted fighter's body that its private zone cannot know.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Told {
    pub(super) stunned: bool,
    pub(super) carried: bool,
    pub(super) hasted: bool,
}

/// Where a client draws a unit: its body's centre in units and its facing in yaw units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
    pub centre: [f32; 3],
    pub facing: u16,
}

impl Standing {
    /// Where `entity` was when it was projected.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn projected(entity: &EntitySnapshot) -> Self {
        Self {
            centre: entity.position.map(|axis| axis as f32),
            facing: entity.facing,
        }
    }

    /// The feet of a body `half` units high from feet to centre, in metres.
    #[allow(clippy::cast_precision_loss)]
    fn feet(self, half: i32) -> [f32; 3] {
        let [x, y, z] = self.centre;
        in_metres([x, y - half as f32, z])
    }
}

/// The bodies of a projection's fighters and foes, in the units' order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectedSkeletons {
    pub fighters: Vec<(PlayerId, FightSkeleton)>,
    pub foes: Vec<(CreatureId, FoeSkeleton)>,
}

/// One projected unit's body.
#[allow(clippy::large_enum_variant)]
enum Shown {
    Fighter(FightSkeleton),
    Foe(FoeSkeleton),
}

fn shown(
    content: &ZoneContent,
    entity: &EntitySnapshot,
    figure: &Figure,
    at: Standing,
) -> Option<Shown> {
    match figure {
        Figure::None => None,
        Figure::Fighter(figure) => {
            let feet = at.feet(crate::PLAYER_HALF_EXTENTS_UNITS[1]);
            let stand = Stand::new(feet, heading(at.facing), HEIGHT);
            let class = ClassChoice::from_appearance(entity.appearance);
            figure.skeleton(content, class, &stand).map(Shown::Fighter)
        }
        Figure::Foe(figure) => {
            let template = CreatureTemplateId::new(entity.appearance);
            let kind = content.foe(template)?;
            let half = content.creature_template(template)?.half_extents[1];
            let stand = Foe::stand(kind, at.feet(half), heading(at.facing));
            let foe = figure.foe(kind);
            let frame = FoeFrame {
                swept: if foe.cutting(kind) {
                    foe_samples(kind, &foe, &stand)
                        .into_iter()
                        .map(|line| line.map(in_units))
                        .collect()
                } else {
                    Vec::new()
                },
                bite: None,
            };
            Some(Shown::Foe(FoeSkeleton::of(kind, &foe, &stand, Some(frame))))
        }
    }
}

/// The bodies `units` show: each projected record with its figure ([`FightProjection::figures`])
/// and where the client draws it. This is all a client draws of the zone's fresh fight, as
/// [`ZoneSimulation::fight_skeletons`] and [`ZoneSimulation::foe_skeletons`] are for whoever holds
/// the zone. `content` is the zone's, which has the foes and the rules.
#[must_use]
pub fn skeletons<'a>(
    content: &ZoneContent,
    units: impl IntoIterator<Item = (&'a EntitySnapshot, &'a Figure, Standing)>,
) -> ProjectedSkeletons {
    let mut out = ProjectedSkeletons::default();
    for (entity, figure, standing) in units {
        match shown(content, entity, figure, standing) {
            Some(Shown::Fighter(skeleton)) => out.fighters.push((entity.id, skeleton)),
            Some(Shown::Foe(skeleton)) => out.foes.push((CreatureId::new(entity.id), skeleton)),
            None => {}
        }
    }
    out
}

/// Where an aimed shot meets a projected unit: the middle of its torso, as in the zone.
fn aim_point(content: &ZoneContent, entity: &EntitySnapshot, figure: &Figure) -> [f32; 3] {
    use sim_fight::figure::{BONE_PARTS, Part};
    let at = Standing::projected(entity);
    let torso = match shown(content, entity, figure, at) {
        Some(Shown::Fighter(skeleton)) => BONE_PARTS
            .iter()
            .position(|part| *part == Part::Torso)
            .map(|torso| skeleton.parts.capsules[torso]),
        Some(Shown::Foe(skeleton)) => skeleton
            .parts
            .iter()
            .position(|part| *part == Part::Torso)
            .map(|torso| skeleton.capsules[torso]),
        None => None,
    };
    torso.map_or(at.centre, |torso| {
        [0, 1, 2].map(|axis| f32::midpoint(torso.a[axis], torso.b[axis]))
    })
}

/// The units `snapshot`'s viewer may attack near a point, each with its aim point, in
/// [`EntityRef`] order.
fn hostile(
    content: &ZoneContent,
    snapshot: &ZoneSnapshot,
    near: [i32; 3],
    radius: i32,
) -> Vec<(EntityRef, [f32; 3])> {
    let figures = snapshot
        .fight
        .as_ref()
        .map_or(&[][..], |fight| fight.figures.as_slice());
    let mut found: Vec<_> = snapshot
        .entities
        .iter()
        .enumerate()
        .filter(|(_, entity)| {
            entity.flags.attackable
                && !entity.flags.dead
                && (entity.kind != EntityKind::Player || entity.id != snapshot.viewer_id)
                && [0, 2].iter().all(|&axis| {
                    (i64::from(entity.position[axis]) - i64::from(near[axis])).abs()
                        <= i64::from(radius)
                })
        })
        .map(|(index, entity)| {
            let figure = figures.get(index).unwrap_or(&Figure::None);
            (entity.entity(), aim_point(content, entity, figure))
        })
        .collect();
    found.sort_unstable_by_key(|&(unit, _)| unit);
    found
}

impl ZoneSimulation {
    /// The figure a unit's record shows ([`Figure`]), the fallen among them.
    pub(crate) fn figure_of(&self, unit: EntityRef) -> Figure {
        if self.content.fight_rules().is_none() {
            return Figure::None;
        }
        match unit {
            EntityRef::Player(id) => self.players.get(&id).map_or(Figure::None, |player| {
                Figure::Fighter(FighterFigure::of(player))
            }),
            EntityRef::Creature(id) => match (self.foe_kind(id), self.creatures.get(&id)) {
                (Some(kind), Some(creature)) => {
                    Figure::Foe(FoeFigure::of(kind, &self.foe_shown(creature)))
                }
                _ => Figure::None,
            },
            EntityRef::Npc(_) | EntityRef::Minion(_) => Figure::None,
        }
    }

    /// The viewer's own fight ([`OwnFight`]); `None` outside the fresh rules.
    pub(crate) fn own_fight(&self, player_id: PlayerId) -> Option<OwnFight> {
        self.content.fight_rules()?;
        let player = self.players.get(&player_id)?;
        Some(OwnFight::of(
            player,
            self.carried(EntityRef::Player(player_id)),
        ))
    }

    /// Whether `player_id` is a client's predicted fighter ([`Told`]).
    pub(super) fn fight_predicted(&self, player_id: PlayerId) -> bool {
        self.fight_frames
            .get(&player_id)
            .is_some_and(|frame| frame.told.is_some())
    }
}

impl MovementPredictor {
    /// Whether the predicted zone plays by the fresh rules.
    #[must_use]
    pub fn fights(&self) -> bool {
        self.zone.content().fight_rules().is_some()
    }

    /// The viewer's fighter starts again from `snapshot`: its fight as the zone has it, the items,
    /// class, bar and cooldowns it plays by. Nothing outside the fresh rules.
    pub(crate) fn restore_fight(&mut self, snapshot: &ZoneSnapshot) {
        let Some(rules) = self.zone.content().fight_rules() else {
            return;
        };
        let Some((own, figure)) = own_figure(snapshot) else {
            return;
        };
        let viewer = &snapshot.viewer;
        self.zone.update_player(PLAYER, |player| {
            // An input applied but not run yet is sent again by the replay.
            player.intents.clear();
            player.class = viewer.class;
            player.level = viewer.level;
            player.health = viewer.health;
            player.resource.value = viewer.resource.map_or(0, |resource| resource.value);
            player.cooldowns.clone_from(&snapshot.cooldowns);
            let slots = figure.slots();
            let hands = [EquipmentSlot::MainHand, EquipmentSlot::OffHand]
                .map(|slot| usize::from(slot.index()));
            if hands
                .iter()
                .any(|&slot| player.equipment.slots()[slot] != slots[slot])
                && let Ok(equipment) = crate::Equipment::from_slots(slots)
            {
                *player.equipment = equipment;
            }
            player.roll = own.roll;
            let kit = super::kit_of(rules, player);
            player.fight.fighter = own.fighter(figure, &kit.kit);
            player.fight.aim = own.aim;
        });
        let frame = self.zone.fight_frames.entry(PLAYER).or_default();
        frame.presses.clear();
        frame.swept = None;
        frame.told = Some(Told {
            stunned: figure.stunned,
            carried: own.carried,
            hasted: snapshot
                .auras
                .iter()
                .any(|aura| aura.kind == AuraKind::Haste),
        });
    }

    /// What the viewer's own fighter shows as predicted, for [`skeletons`] in place of its
    /// projected figure; `None` outside the fresh rules.
    #[must_use]
    pub fn fight_figure(&self) -> Option<Figure> {
        self.fights()
            .then(|| self.zone.figure_of(EntityRef::Player(PLAYER)))
    }

    /// The viewer's view of its fight as predicted ([`ZoneSimulation::fight_view`]).
    #[must_use]
    pub fn fight_view(&self) -> Option<FightView> {
        self.zone.fight_view(PLAYER)
    }

    /// The aim for the centred reticle ([`ZoneSimulation::fight_reticle`]) among the units
    /// `snapshot` shows.
    #[must_use]
    pub fn fight_reticle(
        &self,
        snapshot: &ZoneSnapshot,
        eye: [f32; 3],
        toward: [f32; 3],
    ) -> Option<FightAim> {
        let content = self.zone.content();
        self.zone
            .fight_reticle_among(PLAYER, eye, toward, &|near, radius| {
                hostile(content, snapshot, near, radius)
            })
    }

    /// What `input` would aim at ([`ZoneSimulation::fight_aim_preview`]) among the units
    /// `snapshot` shows.
    #[must_use]
    pub fn fight_aim_preview(
        &self,
        snapshot: &ZoneSnapshot,
        input: FightInput,
        aim: FightAim,
    ) -> Option<FightAimPreview> {
        let content = self.zone.content();
        self.zone
            .fight_aim_preview_among(PLAYER, input, aim, &|near, radius| {
                hostile(content, snapshot, near, radius)
            })
    }
}

/// The viewer's own fight and figure in `snapshot`, whose entities start with the viewer.
fn own_figure(snapshot: &ZoneSnapshot) -> Option<(&OwnFight, &FighterFigure)> {
    let fight = snapshot.fight.as_ref()?;
    match fight.figures.first()? {
        Figure::Fighter(figure) => Some((&fight.own, figure)),
        Figure::Foe(_) | Figure::None => None,
    }
}
