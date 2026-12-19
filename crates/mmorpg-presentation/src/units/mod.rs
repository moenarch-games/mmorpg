//! Shared unit presentation (#184 part 2): procedural units and imported figures,
//! locomotion and action poses, spell visuals and target rings, and the
//! clip choice for imported models. Both clients feed it sampled (interpolated)
//! units and their latest projection; each client then skins its imported models
//! with its own provider and draws everything else exactly as returned.
//!
//! Units stand on the shared presentation relief: a rendered position is the
//! physics position plus `Scenery::height_at` at its XZ, never fed back.
pub mod animation;
pub mod appearance;
pub mod breakables;
pub mod cart;
pub mod chores;
mod combat_marks;
pub use combat_marks::Work as CombatMarkWork;
pub mod contact;
pub mod creator;
pub mod creatures;
pub mod effects;
pub mod face;
pub mod fight_rig;
pub mod garments;
pub mod grip;
pub mod hair;
pub mod imported;
mod interaction_cue;
pub mod kit;
pub mod kit_effects;
pub mod loads;
pub mod player;
pub mod presets;
pub mod resident_look;
pub mod signal;
pub mod strike_aim;
pub mod surface;
pub mod sway;
pub mod swim;
pub mod sword;
mod training_guides;
pub mod traps;
pub mod traversal;

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

use mmorpg_client_model::solo_combat::{CombatOverlay, PresentedCombatEvents};
use mmorpg_core::{
    AbilityId, ClassChoice, CreatureTemplate, CreatureTemplateId, EntityKind, EntityRef,
    EntitySnapshot, HitReaction, PLAYER_HALF_EXTENTS_UNITS, ProjectileKind, PropKind, StrikeAim,
    StrikeHeight, StrikeSide, UNITS_PER_METRE, ZoneContent, ZoneEvent, ZoneSnapshot,
};
use mmorpg_scenery::Scenery;

use crate::colour::shade;
use crate::{
    Draw,
    geometry::{V, metres, position_f32},
};
use imported::{Kind, Loadout, Outfit, Playback, Reaction, Region, Resident};
use kit::{Frame, IQ, Primitive, Resources, offset, qa, qm};
use player::Hat;

/// How much a corpse's imported model darkens.
const CORPSE_TINT: f32 = 0.6;
/// A summoned skeleton that vanishes this close to the viewer (metres, well inside the zone's
/// interest radius) crumbled rather than left the viewer's interest (#1704).
const CRUMBLE_SEEN_METRES: f64 = 30.;
/// How long a crumbled skeleton lies after its `Death` before it goes (seconds).
const CRUMBLE_HOLD_SECONDS: f64 = 0.5;
/// The Druid companion's green tint (#296) on the CC0 wolf model hostile Timber Wolves also use.
pub const COMPANION_TINT: [f32; 3] = [0.6, 1.0, 0.45];
/// How long a sent attack's local wind-up (Atlas 6.6.10) waits for the zone's answer before it
/// lets go: the late-input grace (150 ms) plus an ordinary round trip and a held follow-up's
/// short wait. An acceptance after that still plays its strike, from the start.
pub const PREPARATION_ANSWER_SECONDS: f64 = 0.75;

/// Whether the aura of `ability` stuns (#582): Shield Bash and Gouge.
fn stuns(ability: AbilityId) -> bool {
    mmorpg_core::ability_by_id(ability)
        .and_then(mmorpg_core::Ability::aura)
        .is_some_and(|aura| aura.kind == mmorpg_core::AuraKind::Stun)
}

/// What an imported unit carries: a resident or humanoid enemy its preset's weapons, a player
/// its class's, or what its projected weapon family, named or great weapon shows (#914, #918,
/// #1073), nothing in an empty main hand and no shield in an empty off hand (#1884); nothing
/// for anyone else.
fn carried(
    entity: EntityRef,
    resident: Option<Resident>,
    class: Option<ClassChoice>,
    flags: &mmorpg_core::EntityFlags,
) -> Option<Loadout> {
    match resident {
        Some(resident) => resident.loadout(),
        None if matches!(entity, EntityRef::Player(_)) => class.and_then(|c| {
            Loadout::of_class(c.class).holding(
                flags.weapon,
                flags.named_weapon,
                flags.great_weapon,
                flags.off_hand,
            )
        }),
        None => None,
    }
}

/// Whether a unit is a shield-bearer holding its guard (#953): a living Redbrand Brute in
/// combat, whose shield the zone turns on blows at its front.
fn shield_guards(resident: Option<Resident>, record: &EntitySnapshot) -> bool {
    resident == Some(Resident::RedbrandBrute) && record.flags.in_combat && !record.flags.dead
}

/// The zone's tick against the presentation clock (#1645): how far each projection's tick
/// stands from the presentation time it arrived at, smoothed so the loops it phases run evenly
/// through arrival jitter, and taken afresh after a jump (a reconnect or a stall).
#[derive(Clone, Copy, Debug, Default)]
struct TickClock {
    offset: Option<f64>,
}

impl TickClock {
    /// The share of each arrival's offset the clock moves toward.
    const SMOOTHING: f64 = 0.05;
    /// An arrival this many ticks off the clock resets it.
    const RESET_TICKS: f64 = 30.;

    fn observe(&mut self, tick: u64, seconds: f64) {
        #[allow(clippy::cast_precision_loss)]
        let observed = tick as f64 - seconds * f64::from(mmorpg_core::TICK_HZ);
        self.offset = Some(match self.offset {
            Some(offset) if (observed - offset).abs() < Self::RESET_TICKS => {
                offset + (observed - offset) * Self::SMOOTHING
            }
            _ => observed,
        });
    }

    /// The zone tick at presentation time `seconds`, once a projection has arrived.
    fn at(self, seconds: f64) -> Option<f64> {
        self.offset
            .map(|offset| seconds * f64::from(mmorpg_core::TICK_HZ) + offset)
    }
}

/// The local player's reversible attack preparation (Atlas 6.6.10, #415): an instant ability
/// pressed or aimed but not yet answered by the zone. It only poses the viewer's upper body;
/// commands, eligibility, windows and hits stay the zone's.
#[derive(Clone, Copy, Debug)]
struct LocalPreparation {
    ability: AbilityId,
    /// The directed strike's aim (#154), whose slash winds up (#582).
    aim: Option<StrikeAim>,
    pressed: f64,
    /// Set once the input is sent; a held aim (the directed strike) has none.
    answer_by: Option<f64>,
}

/// A swing's slash leans to a side when its target stands more than this many radians off the
/// swinger's facing (#582).
const SLASH_SIDE_RADIANS: f64 = 0.26;

/// The linear colour factor of an imported model: a companion is tinted green, a corpse
/// darkened, anything else drawn as authored.
fn imported_tint(dead: bool, companion: bool) -> Option<[f32; 3]> {
    let base = companion.then_some(COMPANION_TINT);
    if dead {
        Some(base.unwrap_or([1.0; 3]).map(|c| c * CORPSE_TINT))
    } else {
        base
    }
}

/// A unit as sampled for this frame: its record and interpolated rendered pose.
#[derive(Clone, Debug)]
pub struct SampledUnit {
    pub record: EntitySnapshot,
    /// Body centre in metres: physics position plus relief.
    pub centre: [f32; 3],
    /// Radians, 0 facing +Z, turning toward +X.
    pub yaw: f32,
}

/// How the viewer presents themselves: their class look, headwear and an optional
/// character-selection turntable yaw.
#[derive(Clone, Copy, Debug, Default)]
pub struct Viewer {
    /// The previewed choice while choosing a character, else the zone's.
    pub choice: Option<ClassChoice>,
    pub headwear: Option<Hat>,
    pub preview_yaw: Option<f32>,
    /// The look the viewer is editing (#1371): while choosing or customizing a character, the
    /// page's own; `None` draws the projected one.
    pub look: Option<mmorpg_core::AppearanceView>,
}

pub struct FrameInput<'a> {
    pub snapshot: &'a ZoneSnapshot,
    pub units: &'a [SampledUnit],
    pub viewer: Viewer,
    /// Presentation clock and the step since the previous frame, in seconds.
    pub seconds: f64,
    pub dt: f64,
    pub reduced_motion: bool,
    /// Camera heading. Health bars, which faced it, moved into the clients' screen-space
    /// nameplates (#1651); kept so camera-facing draws need no new input.
    pub bar_yaw: f32,
}

/// What the viewer's own windows say (#619): the clients report them each frame, and the shared
/// presenter turns them into clips. The zone knows none of this; only the windows' contents come
/// from it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Interaction {
    /// The loot window is open: the viewer kneels at the projected corpse while it is in reach.
    pub loot_window: bool,
    /// The NPC a dialogue, quest or vendor window is open toward.
    pub npc: Option<mmorpg_core::NpcId>,
}

/// An imported model to skin and draw this frame.
#[derive(Clone, Debug)]
pub struct ImportedUnit {
    pub fight: Option<fight_rig::CombatPose>,
    pub entity: EntityRef,
    pub id: String,
    pub kind: Kind,
    /// Feet on the ground, turned by the unit's yaw.
    pub root: Frame,
    /// Collision height in metres; the model is scaled to it.
    pub height: f64,
    /// The layered clips to pose (Atlas 6.6.45) and each region's target clip.
    pub animation: imported::Animation,
    /// Linear RGB factor on the model's colours: corpse darkening and the companion's green
    /// (#296); `None` draws the model as authored.
    pub tint: Option<[f32; 3]>,
    /// What the unit carries: a player its class weapons, a guard its sword.
    pub loadout: Option<Loadout>,
    /// A named resident's (#418) or humanoid enemy's (#39) appearance preset; players and
    /// animals have none.
    pub resident: Option<Resident>,
    /// The seed of a [`Resident::varied`] resident's own look: its NPC or creature id, so each
    /// guard or bandit stays the same man across frames and sessions (asset-tooling #380).
    pub variety: Option<u32>,
    /// A player's class starter outfit (asset-tooling #379); residents and animals have none.
    pub outfit: Option<Outfit>,
    /// The living viewer wears their headwear on the posed head (see [`Viewer::headwear`]).
    pub headwear: Option<Option<Hat>>,
    /// A player's resolved look (#1371): its body, hair, face and cosmetic morphs, the same for
    /// every client and viewer; residents, animals and a shifted Druid have none.
    pub look: Option<appearance::PlayerLook>,
    /// How far the loose gear on [`sway::hangs`] sockets swings this frame (Atlas 6.6.39); at
    /// rest it hangs as authored.
    pub swing: sway::Swing,
    /// A bow carrier's shot (#556): through the bow cycle its bow leaves
    /// [`imported::BOW_STOWED_SOCKET`] for [`imported::BOW_HAND_SOCKET`] and its nock follows
    /// the clip's draw; `None` keeps the bow stowed.
    pub bow: Option<imported::BowShot>,
    /// A basic strike's high or low aim (#1315): how far the upper body bends about
    /// [`imported::UPPER_BODY_ROOT`] this frame, radians up; 0 stands upright.
    pub aim: f64,
    /// Its level of detail (#1704): an index into [`imported::LOD_VARIANTS`], 0 for a model
    /// without a chain ([`Kind::lods`]).
    pub level: u8,
}

/// What a unit wears, as far as its loose gear goes: a change starts the spring from rest.
type Dress = (
    Kind,
    Option<Loadout>,
    Option<Resident>,
    Option<u32>,
    Option<Outfit>,
);

/// Where one presented unit stands.
#[derive(Clone, Debug)]
pub struct UnitView {
    pub entity: EntityRef,
    pub id: String,
    /// Feet in metres and yaw in radians.
    pub feet: V,
    pub centre_y: f32,
    pub yaw: f64,
    /// Nameplate anchor above the health bar; imported models raise it over their posed head.
    pub label: [f32; 3],
    /// The unit's procedural body draws within [`UnitFrame::draws`] (empty for imported models).
    pub body: Range<usize>,
}

/// Where one unit stands and faces in a frame ([`UnitPresenter::stance`]).
struct Stance {
    half: [f32; 3],
    /// Feet in metres.
    feet: V,
    /// The unit is the viewer.
    viewer: bool,
    /// Its swing, while one is timed.
    sweep: Option<sword::Swing>,
    /// Facing in radians.
    yaw: f64,
    /// Height of its health bar in metres.
    bar_y: f32,
}

/// `unit-<kind>-<id>`, the prefix of a unit's node IDs.
fn unit_id(entity: EntityRef, id: u32) -> String {
    let name = match entity.kind() {
        EntityKind::Player => "player",
        EntityKind::Creature => "creature",
        EntityKind::Npc => "npc",
        EntityKind::Minion => "minion",
    };
    format!("unit-{name}-{id}")
}

#[derive(Debug, Default)]
pub struct UnitFrame {
    pub draws: Vec<Draw>,
    pub units: Vec<UnitView>,
    pub imported: Vec<ImportedUnit>,
    /// Where each platform a client's kit draws ([`UnitPresenter::set_kit_platforms`]) stands.
    pub platforms: Vec<PlatformView>,
    /// The strike and spell effects of the bundles the client draws (#894).
    pub effects: Vec<kit_effects::Instance>,
    /// The viewer's camera kick from a blow it struck or took (#900), in metres: clients offset
    /// the camera's eye and target by it. Zero under reduced motion.
    pub kick: [f32; 3],
}

/// A moving platform (#56) a kit piece draws (the fortress lifts, #591).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformView {
    pub platform: mmorpg_core::PlatformId,
    /// Bottom centre of the platform's box at the projection's tick, metres.
    pub base: [f32; 3],
}

/// Per-session unit presentation state: geometry cache, locomotion, clip clocks and spell visuals.
pub struct UnitPresenter {
    player_id: u32,
    content: Arc<ZoneContent>,
    scenery: Arc<Scenery>,
    resources: Resources,
    animators: BTreeMap<EntityRef, animation::Animator>,
    playbacks: BTreeMap<EntityRef, Playback>,
    /// The summoned skeletons (#1704) the last frame showed, as sampled then.
    skeletons: BTreeMap<EntityRef, SampledUnit>,
    /// Skeletons the zone let crumble, drawn where they stood through their `Death` until then.
    crumbling: BTreeMap<EntityRef, (SampledUnit, f64)>,
    /// A frame has been drawn: a skeleton first seen after it was just raised.
    framed: bool,
    /// The client's level-of-detail bias, its quality tier's `minScreenSizeScale` (#1704).
    lod_bias: f64,
    /// Each striking unit's high or low aim (#1315), until it straightens.
    aims: BTreeMap<EntityRef, strike_aim::StrikeAim>,
    /// Each imported unit's loose-gear spring (Atlas 6.6.39) and the dress it swings in: a
    /// changed dress starts again from rest.
    sways: BTreeMap<EntityRef, (Dress, sway::Sway)>,
    /// Fall progress of each dead unit; only a witnessed death falls (#27).
    deaths: BTreeMap<EntityRef, Option<f64>>,
    /// The last blow each unit took: its striker and the cut, so a death falls along it (#1802).
    blows: BTreeMap<EntityRef, (EntityRef, Option<mmorpg_core::Cut>)>,
    /// The cut of each striker's sword strike under way (#1802).
    strike_cuts: BTreeMap<EntityRef, mmorpg_core::Cut>,
    /// The projection tick each bursting flask or bomb (#290) was first seen bursting.
    bursts: BTreeMap<u16, u64>,
    effects: effects::Effects,
    training_guides: training_guides::Guides,
    combat_marks: combat_marks::Marks,
    draws_combat_marks: bool,
    /// The pooled strike and spell effects (#894).
    kit_effects: kit_effects::KitEffects,
    durations: BTreeMap<(Kind, String), f32>,
    /// Each model's `humanoid-clips` traversal data (#500), once the client has read it.
    motions: BTreeMap<Kind, traversal::Motions>,
    /// Each imported unit's drawn root through a mantle (#500).
    aligns: BTreeMap<EntityRef, traversal::Align>,
    /// Every ladder's rung grid (#621), and how far each imported unit holding still on a
    /// ladder is drawn lifted so its hands meet the rungs.
    rungs: Vec<crate::climbing::Rungs>,
    rung_lifts: BTreeMap<EntityRef, f64>,
    ready: BTreeSet<Kind>,
    /// The units whose own look the client cannot draw yet though their kind is loaded.
    awaited: BTreeSet<EntityRef>,
    /// The client draws the residents' appearance presets on the Ranger (#418).
    residents: bool,
    /// The viewer's equipment as last projected: its armour replaces outfit pieces.
    equipment: Option<mmorpg_core::Equipment>,
    structures: crate::structures::Structures,
    summoned: crate::summoned::Summoned,
    /// How the imported models' body regions blend; the Action Lab tunes it (#384).
    blend: imported::Blend,
    /// The local player's unanswered attack preparation.
    preparation: Option<LocalPreparation>,
    /// The zone's tick against the presentation clock (#1645), which phases players' loops.
    tick_clock: TickClock,
    provisional_swing: Option<u32>,
    provisional_impact: Option<u32>,
    /// The predicted ability start seen (#1764): its press, whether it played a cast clip and
    /// whether its refusal stopped it.
    provisional_cast: Option<(u32, bool, bool)>,
    /// The development body overlay (#39): each unit's authoritative body drawn over its model.
    bodies: bool,
    /// Each unit under a stun the client saw the zone apply, until when (#582).
    stuns: BTreeMap<EntityRef, f64>,
    /// Each unit under Rapid Fire's haste the client saw the zone apply, until when (#607).
    hastes: BTreeMap<EntityRef, f64>,
    /// Each signaler holding its horn (#952), while its call runs or until it is put away.
    horns: BTreeMap<EntityRef, signal::Horn>,
    /// Each unit showing a timed swing (#679), until its sweep ends: its sweep report adds no
    /// second swing.
    timed_swings: BTreeMap<EntityRef, sword::Swing>,
    /// Swings that covered nobody, for alternating their forehand and backhand slashes (#582).
    whiffs: u32,
    /// Ordinary hits shown, for alternating the light hits left and right (#885).
    hits: u32,
    /// The zone's hit reaction each unit was last projected with and the ticks since its blow
    /// (#1627): a new one, or the same one starting over, plays from its blow.
    reactions: BTreeMap<EntityRef, (HitReaction, u8)>,
    /// A predicted flinch (Atlas 5.9.i1514): its unit and when it began, which the zone's
    /// confirmed flinch takes over without starting again.
    provisional_flinch: Option<(EntityRef, f64)>,
    /// Beasts last seen out of combat: each turns alert as it starts a fight (#889).
    calm: BTreeSet<EntityRef>,
    /// Platforms a client's kit draws instead of their procedural pillar (#591).
    kit_platforms: BTreeSet<mmorpg_core::PlatformId>,
    /// Where each caster's spell starts in the world, as its client posed it last frame
    /// ([`UnitPresenter::set_channel_origins`]).
    channel_origins: BTreeMap<EntityRef, V>,
    /// What the viewer's windows are open toward (#619).
    interaction: Interaction,
    /// The Interact prompt's cue (#1649): the one object to ring this frame.
    interaction_cue: Option<mmorpg_client_model::interaction::Cue>,
    /// The doors last projected, so a flip plays a unit's door clip (#619).
    doors: BTreeMap<mmorpg_core::DoorId, bool>,
    /// The viewer's copper and quest log as last projected: a change with a vendor or quest
    /// window open is the zone completing the trade or the quest (#619).
    copper: Option<u32>,
    quest_log: Option<(usize, usize)>,
    /// The viewer's quests last projected, to see which one a window just added (#619).
    quest_entries: BTreeSet<u32>,
    /// The objective each NPC last pointed the viewer toward (#619).
    directing: BTreeMap<EntityRef, [i32; 2]>,
    /// Private-home residents last seen asleep in bed: getting up is a knock (#619).
    sleepers: BTreeSet<mmorpg_core::NpcId>,
    /// How far each resident has eased onto its bed, 0 to 1 (#619).
    rests: BTreeMap<EntityRef, f64>,
    /// The last confirmed blow each unit took, for its recoil (#900).
    recoils: BTreeMap<EntityRef, contact::Impact>,
    /// The last confirmed blow the viewer struck or took, for the camera kick (#900).
    kick: Option<contact::Impact>,
    /// Each imported unit's drawn root held by a strike's planted feet (#900).
    foot_locks: BTreeMap<EntityRef, contact::FootLock>,
}

impl UnitPresenter {
    #[must_use]
    pub fn new(player_id: u32, content: Arc<ZoneContent>, scenery: Arc<Scenery>) -> Self {
        let structures = crate::structures::Structures::on_scenery(content.pieces(), &scenery);
        let rungs = crate::climbing::rungs(&scenery);
        Self {
            structures,
            summoned: crate::summoned::Summoned::default(),
            player_id,
            content,
            scenery,
            resources: Resources::default(),
            animators: BTreeMap::new(),
            playbacks: BTreeMap::new(),
            skeletons: BTreeMap::new(),
            crumbling: BTreeMap::new(),
            framed: false,
            lod_bias: 1.,
            aims: BTreeMap::new(),
            sways: BTreeMap::new(),
            deaths: BTreeMap::new(),
            blows: BTreeMap::new(),
            strike_cuts: BTreeMap::new(),
            bursts: BTreeMap::new(),
            effects: effects::Effects::default(),
            training_guides: training_guides::Guides::default(),
            combat_marks: combat_marks::Marks::default(),
            draws_combat_marks: true,
            kit_effects: kit_effects::KitEffects::default(),
            durations: BTreeMap::new(),
            motions: BTreeMap::new(),
            aligns: BTreeMap::new(),
            rungs,
            rung_lifts: BTreeMap::new(),
            ready: BTreeSet::new(),
            awaited: BTreeSet::new(),
            residents: false,
            equipment: None,
            blend: imported::Blend::default(),
            preparation: None,
            tick_clock: TickClock::default(),
            provisional_swing: None,
            provisional_impact: None,
            provisional_cast: None,
            bodies: false,
            stuns: BTreeMap::new(),
            hastes: BTreeMap::new(),
            horns: BTreeMap::new(),
            timed_swings: BTreeMap::new(),
            whiffs: 0,
            hits: 0,
            reactions: BTreeMap::new(),
            provisional_flinch: None,
            calm: BTreeSet::new(),
            kit_platforms: BTreeSet::new(),
            channel_origins: BTreeMap::new(),
            interaction: Interaction::default(),
            interaction_cue: None,
            doors: BTreeMap::new(),
            copper: None,
            quest_log: None,
            quest_entries: BTreeSet::new(),
            directing: BTreeMap::new(),
            sleepers: BTreeSet::new(),
            rests: BTreeMap::new(),
            recoils: BTreeMap::new(),
            kick: None,
            foot_locks: BTreeMap::new(),
        }
    }

    /// What the viewer's own windows are open toward this frame (#619).
    pub const fn set_interaction(&mut self, interaction: Interaction) {
        self.interaction = interaction;
    }

    /// The object the Interact prompt names (#1649), from
    /// [`mmorpg_client_model::interaction::prompt`]; `None` hides the cue. Clients set it whenever
    /// the prompt changes; it never changes the selection, aim or picking.
    pub const fn set_interaction_cue(
        &mut self,
        cue: Option<mmorpg_client_model::interaction::Cue>,
    ) {
        self.interaction_cue = cue;
    }

    /// Where each caster's spell starts this frame (#612): the world position, metres, of its
    /// [`imported::Animation::channel`] point on the hand the client posed, the palm or the
    /// staff's head. The next frames' beams, drains and chains start there; a unit missing
    /// from `origins` falls back to its chest.
    pub fn set_channel_origins(&mut self, origins: impl IntoIterator<Item = (EntityRef, V)>) {
        self.channel_origins = origins.into_iter().collect();
    }

    /// The platforms a client's kit draws (the fortress kit's lifts, #591): their procedural
    /// pillar is not drawn, and [`UnitFrame::platforms`] says where each stands instead.
    pub fn set_kit_platforms(&mut self, platforms: BTreeSet<mmorpg_core::PlatformId>) {
        self.kit_platforms = platforms;
    }

    /// Whether the client draws the `strike-effects` and `spell-effects` bundles (#894): then
    /// [`UnitFrame::effects`] carries the strikes, impacts, shots, beams, Frost Nova and heals,
    /// and their primitive stand-ins are not drawn.
    pub fn set_effect_kits(&mut self, drawn: bool) {
        self.kit_effects.set_drawn(drawn);
    }

    /// Shows or hides the development body overlay (#39): every unit's authoritative collision
    /// body (an upright capsule, or a resident's fixed box) as a translucent shape over the
    /// presented model, so a gross mismatch between the two is visible. Presentation only.
    pub fn set_body_overlay(&mut self, shown: bool) {
        self.bodies = shown;
    }

    pub fn set_training_geometry(&mut self, shown: bool) {
        self.training_guides.set_shown(shown);
    }

    /// Keeps every landed sword blow's contact on its target (#1817), as the combat sandbox reads a
    /// fight afterwards, or lets them go. Presentation only.
    pub fn set_hit_marks(&mut self, kept: bool) {
        self.effects.keep_hits(kept);
    }

    /// The verified replay's retained contacts through its current tick.
    pub fn replace_hit_marks(&mut self, events: &[ZoneEvent]) {
        self.effects.replace_hit_marks(events);
    }

    /// Whether the body overlay is shown.
    #[must_use]
    pub const fn body_overlay(&self) -> bool {
        self.bodies
    }

    /// The local player pressed (or began aiming) an attack with `ability` at `now`: the viewer
    /// winds up at once (Atlas 6.6.10) until the zone answers. A cast-time ability shows the
    /// zone's cast instead and does not prepare. A newer press supersedes an older one.
    pub fn prepare(&mut self, ability: AbilityId, now: f64) {
        let instant = mmorpg_core::ability_by_id(ability)
            .is_some_and(|definition| definition.cast.ticks() == 0);
        self.preparation = instant.then_some(LocalPreparation {
            ability,
            aim: None,
            pressed: now,
            answer_by: None,
        });
    }

    /// The directed strike being prepared aims at `aim` (#154): its wind-up shows that slash
    /// (#582). Presentation only; the zone resolves the aim it is sent.
    pub fn aim_preparation(&mut self, aim: StrikeAim) {
        if let Some(preparation) = &mut self.preparation {
            preparation.aim = Some(aim);
        }
    }

    /// The prepared input went to the zone at `now`; without an answer by
    /// [`PREPARATION_ANSWER_SECONDS`] later the wind-up lets go.
    pub fn prepared_sent(&mut self, now: f64) {
        if let Some(preparation) = &mut self.preparation {
            preparation.answer_by = Some(now + PREPARATION_ANSWER_SECONDS);
        }
    }

    /// Lost focus, a menu, a retired input context or a superseding gesture: the wind-up fades
    /// without an attack.
    pub fn abandon_preparation(&mut self) {
        self.preparation = None;
    }

    /// The ability the local player is winding up, if any.
    #[must_use]
    pub fn preparing(&self) -> Option<AbilityId> {
        self.preparation.map(|preparation| preparation.ability)
    }

    /// Tunes how the imported models' body regions blend (the Action Lab, #384); clamped.
    pub fn set_blend(&mut self, blend: imported::Blend) {
        self.blend = blend.clamped();
    }

    /// The blend in use.
    #[must_use]
    pub const fn blend(&self) -> imported::Blend {
        self.blend
    }

    /// The client has loaded the residents' appearance presets (#418): once the Ranger is ready
    /// too, the named residents can be drawn in their own outfits.
    pub fn residents_ready(&mut self) {
        self.residents = true;
    }

    /// The client's level-of-detail bias (#1704): its quality tier's `minScreenSizeScale`, 1 on
    /// the high tier; a larger bias draws coarser levels nearer.
    pub fn set_lod_bias(&mut self, bias: f64) {
        self.lod_bias = if bias.is_finite() && bias > 0. {
            bias
        } else {
            1.
        };
    }

    /// An imported model is loaded: its clip lengths in seconds. Its units can now appear.
    pub fn model_ready(&mut self, kind: Kind, clips: impl IntoIterator<Item = (String, f32)>) {
        for (clip, seconds) in clips {
            self.durations.insert((kind, clip), seconds);
        }
        self.ready.insert(kind);
    }

    /// The units whose own look (a resident's outfit, a player's garments) the client cannot
    /// draw yet though their kind is loaded (#1470); it takes each off again once it can.
    pub fn set_awaited(&mut self, units: BTreeSet<EntityRef>) {
        self.awaited = units;
    }

    /// The model and appearance preset a unit needs, independent of what has loaded.
    fn art(&self, entity: EntityRef, record: &EntitySnapshot) -> Option<(Kind, Option<Resident>)> {
        let resident = match entity {
            EntityRef::Npc(id) => self
                .content
                .npc(id)
                .and_then(|npc| Resident::of_name(&npc.name)),
            EntityRef::Creature(_) => self
                .content
                .creature_template(CreatureTemplateId::new(record.appearance))
                .and_then(|template| Resident::of_creature(&template.name)),
            EntityRef::Player(_) | EntityRef::Minion(_) => None,
        };
        match resident {
            Some(preset) => Some((Kind::Ranger, Some(preset))),
            None => Kind::of(entity, record, &self.content).map(|kind| (kind, None)),
        }
    }

    fn drawable(&self, entity: EntityRef, (kind, resident): (Kind, Option<Resident>)) -> bool {
        self.ready.contains(&kind)
            && (resident.is_none() || self.residents)
            && !self.awaited.contains(&entity)
    }

    /// The imported kinds `snapshot`'s units are drawn with and that are not loaded yet
    /// (#1470): what a client that loads its art piece by piece fetches next.
    #[must_use]
    pub fn unloaded_kinds(&self, snapshot: &ZoneSnapshot) -> BTreeSet<Kind> {
        snapshot
            .entities
            .iter()
            .filter_map(|record| self.art(record.entity(), record).map(|(kind, _)| kind))
            .filter(|kind| !self.ready.contains(kind))
            .collect()
    }

    /// Whether `snapshot` shows a unit drawn in a resident's appearance preset (a named
    /// resident, a humanoid enemy) before the presets are loaded (#1821): a client that loads
    /// its art piece by piece fetches them next, wherever the unit stands.
    #[must_use]
    pub fn awaits_residents(&self, snapshot: &ZoneSnapshot) -> bool {
        !self.residents
            && snapshot.entities.iter().any(|record| {
                self.art(record.entity(), record)
                    .is_some_and(|(_, resident)| resident.is_some())
            })
    }

    /// An imported model's `humanoid-clips` traversal data (#500): its climb loops' speeds and
    /// its mantles' ledge heights and authored root paths. Until then the climb loops play at
    /// the zone's speeds and the mantles stay on the projected body.
    pub fn model_motions(&mut self, kind: Kind, motions: traversal::Motions) {
        self.motions.insert(kind, motions);
    }

    /// A new connection epoch: drop every per-unit and visual state.
    pub fn reset(&mut self) {
        self.interaction_cue = None;
        self.animators.clear();
        self.playbacks.clear();
        self.skeletons.clear();
        self.crumbling.clear();
        self.framed = false;
        self.sways.clear();
        self.aligns.clear();
        self.rung_lifts.clear();
        self.deaths.clear();
        self.stuns.clear();
        self.hastes.clear();
        self.calm.clear();
        self.bursts.clear();
        self.effects.clear();
        self.training_guides.clear();
        self.combat_marks = combat_marks::Marks::default();
        self.kit_effects.clear();
        self.doors.clear();
        self.copper = None;
        self.quest_log = None;
        self.quest_entries.clear();
        self.directing.clear();
        self.sleepers.clear();
        self.rests.clear();
        self.recoils.clear();
        self.reactions.clear();
        self.provisional_flinch = None;
        self.kick = None;
        self.foot_locks.clear();
        self.equipment = None;
        self.preparation = None;
        self.provisional_swing = None;
        self.provisional_impact = None;
        self.provisional_cast = None;
        self.resources = Resources::default();
        self.structures =
            crate::structures::Structures::on_scenery(self.content.pieces(), &self.scenery);
        self.summoned = crate::summoned::Summoned::default();
    }

    /// The WebGPU page's layout-only presenter leaves contact geometry to the renderer.
    pub fn set_combat_marks(&mut self, drawn: bool) {
        if self.draws_combat_marks && !drawn {
            self.combat_marks = combat_marks::Marks::default();
        }
        self.draws_combat_marks = drawn;
    }

    #[must_use]
    pub const fn combat_mark_work(&self) -> CombatMarkWork {
        self.combat_marks.work
    }

    /// This projection already has surface-specific contact feedback for the viewer's blow.
    #[must_use]
    pub fn has_material_contact(&self, source: EntityRef, target: EntityRef) -> bool {
        source == EntityRef::Player(self.player_id)
            && self.combat_marks.confirmed.contains(&Some(target))
    }

    /// Observes a newly received projection; spell visuals start from its events.
    pub fn push(&mut self, snapshot: &ZoneSnapshot, seconds: f64) {
        self.push_after_prediction(snapshot, seconds, PresentedCombatEvents::default());
    }

    /// Observes confirmed outcomes, skipping only animations this presenter already played.
    pub fn push_after_prediction(
        &mut self,
        snapshot: &ZoneSnapshot,
        seconds: f64,
        presented: PresentedCombatEvents,
    ) {
        self.tick_clock.observe(snapshot.tick, seconds);
        let anchors = snapshot
            .entities
            .iter()
            .map(|e| {
                let half = self.half(e.entity(), e);
                let p = self.rendered(e.position);
                (
                    e.entity(),
                    effects::Anchor {
                        feet: [f64::from(p[0]), f64::from(p[1] - half[1]), f64::from(p[2])],
                        centre: f64::from(p[1]),
                        yaw: f64::from(e.facing) / 65536. * std::f64::consts::TAU,
                        channel: None,
                        strike_pitch: None,
                    },
                )
            })
            .collect();
        // The sheet comes only on change ticks; it holds until the next one.
        if let Some(equipment) = snapshot.equipment {
            self.equipment = Some(equipment);
        }
        if self.draws_combat_marks {
            self.combat_marks.observe(
                snapshot,
                &self.content,
                &self.scenery,
                self.equipment,
                seconds,
            );
        }
        let contacts = &self.combat_marks.confirmed;
        let content = &self.content;
        let family = |entity: EntityRef| match entity {
            EntityRef::Creature(_) => snapshot
                .entities
                .iter()
                .find(|unit| unit.entity() == entity)
                .and_then(|unit| {
                    content.creature_template(CreatureTemplateId::new(unit.appearance))
                })
                .map(|template| template.family),
            _ => None,
        };
        let start = presented
            .start
            .filter(|&(_, sequence)| self.provisional_swing == Some(sequence))
            .map(|(index, _)| index);
        let impact = presented
            .impact
            .filter(|&(_, sequence)| self.provisional_impact == Some(sequence))
            .map(|(index, _)| index);
        self.effects.push(
            snapshot,
            seconds,
            &anchors,
            contacts,
            family,
            [start, impact],
        );
        let scenery = &self.scenery;
        self.kit_effects
            .push(snapshot, seconds, &anchors, contacts, |position| {
                rendered_on(scenery, position)
            });
        // Accepted strikes start their clips (Atlas 6.6.45): the event, never a clip, is the
        // attack. Every received projection is read, so a frame spanning several ticks keeps them.
        self.social(snapshot, seconds);
        self.alert(snapshot, seconds);
        self.horns.retain(|_, horn| horn.held(seconds));
        let skip = |candidate: Option<(usize, u32)>, sequence| {
            candidate
                .filter(|&(_, predicted)| sequence == Some(predicted))
                .map(|(index, _)| index)
        };
        let cast = skip(
            presented.cast,
            self.provisional_cast
                .filter(|&(_, played, _)| played)
                .map(|(sequence, ..)| sequence),
        );
        // The zone's hit reactions (#1627) begin before this projection's blows hold them.
        self.projected_reactions(snapshot, seconds);
        self.animate_events(
            snapshot,
            snapshot
                .events
                .iter()
                .enumerate()
                .filter_map(|(index, event)| {
                    (Some(index) != start && Some(index) != impact && Some(index) != cast)
                        .then_some(*event)
                }),
            seconds,
        );
    }

    /// Presents just the reversible local animation and minor contact reaction.
    pub fn predict_combat(
        &mut self,
        snapshot: &ZoneSnapshot,
        overlay: CombatOverlay,
        seconds: f64,
    ) {
        use mmorpg_core::{PredictedStrike, StrikeVariant, WeaponFamily};
        let source = EntityRef::Player(snapshot.viewer_id);
        if overlay.swing.is_none() {
            self.effects.clear_provisional_slash();
        }
        if let Some(swing) = overlay.swing
            && self.provisional_swing != Some(swing.sequence)
            && self.class_of(snapshot, source).is_some()
        {
            self.provisional_swing = Some(swing.sequence);
            let event = match swing.attack {
                PredictedStrike::Basic { aim } => ZoneEvent::StrikeBegan {
                    source,
                    family: WeaponFamily::Sword,
                    variant: StrikeVariant::First,
                    contact: swing.contact_ticks,
                    aim,
                },
                PredictedStrike::Directed { aim } if swing.active_ticks > 0 => {
                    ZoneEvent::SwingBegan {
                        source,
                        ability: mmorpg_core::ability::ids::HEROIC_STRIKE,
                        facing: swing.facing,
                        aim,
                        startup: u8::try_from(swing.contact_ticks).unwrap_or_default(),
                        active: u8::try_from(swing.active_ticks).unwrap_or_default(),
                    }
                }
                PredictedStrike::Directed { aim } => ZoneEvent::StrikeSwept {
                    source,
                    target: None,
                    ability: mmorpg_core::ability::ids::HEROIC_STRIKE,
                    aim,
                },
            };
            self.effects.predict_slash(event, seconds);
            self.animate_events(snapshot, std::iter::once(event), seconds);
        }
        // A pressed cast starts its clip at once (#1764); an instant's wind-up is the local
        // preparation's (Atlas 6.6.10). The zone's own start is then skipped; its refusal stops
        // the clip.
        if let Some(cast) = overlay.cast
            && self.provisional_cast.map(|(sequence, ..)| sequence) != Some(cast.sequence)
            && self.class_of(snapshot, source).is_some()
        {
            let bar = cast.bar();
            self.provisional_cast = Some((cast.sequence, bar.is_some(), false));
            if let Some((_, total)) = bar {
                let started = seconds - f64::from(cast.elapsed) / f64::from(mmorpg_core::TICK_HZ);
                self.cast(snapshot, source, cast.ability, total, started);
            }
        }
        if let Some(refused) = overlay.refused_cast
            && self.provisional_cast == Some((refused, true, false))
        {
            self.provisional_cast = Some((refused, true, true));
            if let Some(playback) = self.playbacks.get_mut(&source) {
                playback.cancel(None, false, seconds);
            }
        }
        if overlay.impact.is_none() {
            self.effects.clear_provisional_contact();
        }
        if let Some(impact) = overlay.impact
            && self.provisional_impact != Some(impact.sequence)
            && self.class_of(snapshot, impact.target).is_some()
        {
            self.provisional_impact = Some(impact.sequence);
            self.effects.predict_contact(
                source,
                impact.target,
                combat_marks::Landed {
                    offset: impact.geometry.offset,
                    yaw: impact.geometry.yaw,
                    rise: impact.geometry.rise,
                },
                seconds,
            );
            self.react(snapshot, impact.target, Reaction::Chest, seconds);
            self.provisional_flinch = Some((impact.target, seconds));
            self.impact(snapshot, source, [source, impact.target], seconds);
        }
    }

    /// Keeps the striker and cut of each blow a unit takes (#1802), so its death falls along
    /// the cut: a sword strike's cut comes from the strike table's row.
    fn remember_blow(&mut self, event: ZoneEvent) {
        match event {
            ZoneEvent::StrikeBegan {
                source,
                family,
                variant,
                ..
            } => {
                match mmorpg_core::sword_row_of(family, variant) {
                    Some(row) => self.strike_cuts.insert(source, row.cut),
                    None => self.strike_cuts.remove(&source),
                };
            }
            ZoneEvent::AttackPerformed {
                source,
                target: Some(target),
            } => {
                let cut = self.strike_cuts.get(&source).copied();
                self.blows.insert(target, (source, cut));
            }
            ZoneEvent::StrikeSwept {
                source,
                target: Some(target),
                aim,
                ..
            } => {
                let cut = mmorpg_core::directed_row(aim).cut;
                self.blows.insert(target, (source, Some(cut)));
            }
            _ => {}
        }
    }

    fn animate_events(
        &mut self,
        snapshot: &ZoneSnapshot,
        events: impl Iterator<Item = ZoneEvent>,
        seconds: f64,
    ) {
        let viewer = EntityRef::Player(snapshot.viewer_id);
        // A swing covering several units reports one attack each; it is still one swing, so a
        // twin-dagger holder alternates hands per swing (#603).
        let mut swingers = BTreeSet::new();
        for event in events {
            self.remember_blow(event);
            if let ZoneEvent::AttackPerformed { source, .. } = event
                && !swingers.insert(source)
            {
                continue;
            }
            // Reactions and casts (#538) follow the zone's resolved blows and casts.
            match event {
                ZoneEvent::DamageTaken {
                    source,
                    target,
                    critical,
                    ..
                }
                | ZoneEvent::DamageDealt {
                    source,
                    target,
                    critical,
                    ..
                }
                | ZoneEvent::DamageObserved {
                    source,
                    target,
                    critical,
                    ..
                } => {
                    // The zone's projection carries a player's or creature's reaction (#1627);
                    // a minion, which has none, flinches at the blow.
                    if let EntityRef::Minion(_) = target {
                        let reaction = if critical {
                            Reaction::Head
                        } else {
                            Reaction::Chest
                        };
                        self.react(snapshot, target, reaction, seconds);
                    }
                    self.impact(snapshot, viewer, [source, target], seconds);
                }
                ZoneEvent::Blocked { target, .. } => {
                    self.react(snapshot, target, Reaction::Block, seconds);
                }
                // A timed swing (#679) winds up and holds through its startup, then sweeps.
                ZoneEvent::SwingBegan {
                    source,
                    ability,
                    facing,
                    aim,
                    startup,
                    active,
                } => {
                    self.timed_swing(
                        snapshot,
                        viewer,
                        source,
                        (ability, aim, facing),
                        [startup, active],
                        seconds,
                    );
                }
                // Two blades met (#679): both recoil as from a block, and neither swing sweeps on.
                ZoneEvent::Clashed {
                    source,
                    target,
                    kind: mmorpg_core::ClashKind::Swings,
                } => {
                    for unit in [source, target] {
                        self.timed_swings.remove(&unit);
                        self.react(snapshot, unit, Reaction::Block, seconds);
                    }
                }
                // A basic strike (#885) winds up now, its clip fitted to the zone's contact.
                ZoneEvent::StrikeBegan {
                    source,
                    family,
                    variant,
                    contact,
                    aim,
                } => {
                    self.melee_strike(snapshot, source, (family, variant), (contact, aim), seconds);
                }
                // A beast's attack (#889) winds up now; its authored bite is the zone's contact.
                ZoneEvent::CreatureAttackBegan { source, attack, .. } => {
                    self.creature_attack(snapshot, source, attack, seconds);
                }
                // Each death falls its own way (#885), where the model has several.
                ZoneEvent::Died { entity, .. } => {
                    let variant = match entity {
                        EntityRef::Player(id) => id,
                        EntityRef::Creature(id) => id.get(),
                        EntityRef::Npc(id) => id.get(),
                        EntityRef::Minion(id) => id.get(),
                    };
                    // A sword's killing blow fells the body along its cut (#1802).
                    #[allow(clippy::cast_possible_truncation)]
                    let fall = self
                        .blows
                        .remove(&entity)
                        .and_then(|(source, cut)| death_fall(snapshot, entity, source, cut))
                        .unwrap_or((variant % 3) as u8);
                    self.playbacks.entry(entity).or_default().died(fall);
                    self.horns.remove(&entity);
                }
                // A signaler's completed call (#952) lowers the horn and puts it away.
                ZoneEvent::AbilityUsed {
                    source,
                    ability: mmorpg_core::ability::ids::SIGNAL_HORN,
                    ..
                } => {
                    let end = self
                        .class_of(snapshot, source)
                        .and_then(|(kind, ..)| self.clip(kind, signal::END));
                    let until = end.map_or(seconds, |(clip, duration)| {
                        self.playbacks.entry(source).or_default().strike(
                            clip,
                            duration,
                            Region::Whole,
                            seconds,
                        );
                        seconds + f64::from(duration)
                    });
                    self.horns.insert(source, signal::Horn::Until(until));
                }
                // A broken call (#952) knocks the horn loose.
                ZoneEvent::Interrupted {
                    target,
                    ability: mmorpg_core::ability::ids::SIGNAL_HORN,
                    ..
                } => {
                    let interrupted = self
                        .class_of(snapshot, target)
                        .and_then(|(kind, ..)| self.clip(kind, signal::INTERRUPTED));
                    if let Some(playback) = self.playbacks.get_mut(&target) {
                        playback.cancel(interrupted, false, seconds);
                    }
                    self.horns
                        .insert(target, signal::Horn::Until(seconds + signal::DROP_SECONDS));
                }
                ZoneEvent::GuardBroken { target, .. } => {
                    self.react(snapshot, target, Reaction::GuardBreak, seconds);
                }
                ZoneEvent::CastStarted {
                    source,
                    ability,
                    ticks,
                    ..
                } => {
                    self.cast(snapshot, source, ability, ticks, seconds);
                }
                // A stun the zone applied reels its target until it ends (#582).
                ZoneEvent::AuraApplied {
                    target,
                    ability,
                    ticks,
                    ..
                } if stuns(ability) => {
                    let until = seconds + f64::from(ticks) / f64::from(mmorpg_core::TICK_HZ);
                    self.stuns.insert(target, until);
                    self.timed_swings.remove(&target);
                }
                ZoneEvent::AuraRemoved {
                    target, ability, ..
                } if stuns(ability) => {
                    self.stuns.remove(&target);
                }
                // Rapid Fire's haste (#607): its shots loose the rapid release until it ends.
                ZoneEvent::AuraApplied {
                    target,
                    ability: mmorpg_core::ability::ids::RAPID_FIRE,
                    ticks,
                    ..
                } => {
                    let until = seconds + f64::from(ticks) / f64::from(mmorpg_core::TICK_HZ);
                    self.hastes.insert(target, until);
                }
                ZoneEvent::AuraRemoved {
                    target,
                    ability: mmorpg_core::ability::ids::RAPID_FIRE,
                    ..
                } => {
                    self.hastes.remove(&target);
                }
                ZoneEvent::Interrupted {
                    target, ability, ..
                } => {
                    let Some((kind, class, loadout)) = self.class_of(snapshot, target) else {
                        continue;
                    };
                    // A caster's broken cast or channel flinches out of it (#609); any other
                    // lets its hold down.
                    let interrupted = kind
                        .clips()
                        .caster
                        .filter(|_| kind.cast_style(ability).is_some())
                        .and_then(|caster| self.clip(kind, caster.interrupted));
                    let cancel = if interrupted.is_some() {
                        Some((interrupted, true))
                    } else {
                        kind.cast(class, loadout)
                            .map(|cycle| (self.clip(kind, cycle.cancel), false))
                    };
                    if let Some((cancel, upper)) = cancel
                        && let Some(playback) = self.playbacks.get_mut(&target)
                    {
                        playback.cancel(cancel, upper, seconds);
                    }
                }
                _ => {}
            }
            // The zone answers the local wind-up (Atlas 6.6.10): a refusal, or a cast it began
            // instead, lets it go; its accepted strike commits it below.
            // A held bow draw (#607) has sent nothing yet, so no refusal can answer it.
            if self.preparation.is_some()
                && match event {
                    ZoneEvent::Error { .. } => self
                        .preparation
                        .is_some_and(|preparation| preparation.answer_by.is_some()),
                    ZoneEvent::CastStarted { source, .. } => source == viewer,
                    _ => false,
                }
            {
                self.preparation = None;
            }
            // The strike's clip ability and aim, and the ability an accepted action resolved. A
            // directed strike slashes toward its aim; an ordinary swing toward where its target
            // stands from the swinger (#582), derived here from the projection.
            // A supportive ability on another player touches the ally (#609).
            let (source, ability, aim, resolved, ally) = match event {
                // A player's basic strike showed when it began (#885); its contact adds none.
                ZoneEvent::AttackPerformed {
                    source: EntityRef::Player(_),
                    ..
                } => continue,
                ZoneEvent::AttackPerformed { source, target } => (
                    source,
                    None,
                    Some(self.swing_aim(snapshot, source, target)),
                    None,
                    false,
                ),
                ZoneEvent::StrikeSwept {
                    source,
                    ability,
                    aim,
                    ..
                } if !self
                    .timed_swings
                    .get(&source)
                    .is_some_and(|swing| seconds <= swing.until()) =>
                {
                    (source, Some(ability), Some(aim), Some(ability), false)
                }
                // A horn call's end showed above (#952).
                ZoneEvent::AbilityUsed {
                    ability: mmorpg_core::ability::ids::SIGNAL_HORN,
                    ..
                } => continue,
                ZoneEvent::AbilityUsed {
                    source,
                    ability,
                    target,
                } => (
                    source,
                    Some(ability),
                    None,
                    Some(ability),
                    target.is_some_and(|target| {
                        target != source && matches!(target, EntityRef::Player(_))
                    }),
                ),
                _ => continue,
            };
            // Only the zone's accepted action commits the prepared swing.
            let commits = source == viewer
                && resolved.is_some()
                && resolved == self.preparation.map(|preparation| preparation.ability);
            if commits {
                self.preparation = None;
            }
            let Some((kind, class, loadout)) = self.class_of(snapshot, source) else {
                continue;
            };
            // A charge rushes rather than swings (#582).
            if ability == Some(mmorpg_core::ability::ids::CHARGE)
                && kind
                    .clips()
                    .sword
                    .is_some_and(|sword| self.duration(kind, sword.charge_run) > 0.)
            {
                self.playbacks.entry(source).or_default().charge(seconds);
                continue;
            }
            // Raise Skeleton's kneel and Call Companion's whistle play their release through the
            // cast (#609): its completion adds nothing.
            if let Some(released) = ability
                .and_then(|ability| kind.cast_style(ability))
                .and_then(imported::CastStyle::released)
                && self.duration(kind, released) > 0.
            {
                continue;
            }
            let swing = self.playbacks.get(&source).map_or(0, Playback::swings);
            let hasted = self.hasted(snapshot, source, seconds);
            let (clip, item) =
                self.strike_clip(kind, class, loadout, ability, aim, ally, swing, hasted);
            let duration = self.duration(kind, clip);
            let region = kind.strike_region(clip);
            // A bow shot recovers after its release (#538), a crossbow shot reloads (#607).
            let recovery = kind
                .cycle_of(clip)
                .and_then(|cycle| cycle.recovery)
                .and_then(|recovery| self.clip(kind, recovery));
            let playback = self.playbacks.entry(source).or_default();
            if commits {
                // The committed swing continues the wind-up.
                playback.commit(clip, duration, region, seconds);
            } else {
                playback.strike(clip, duration, region, seconds);
            }
            if ability.is_none() {
                playback.swung();
            }
            if let Some(item) = item {
                playback.throwing(item);
            }
            if let Some((recovery, length)) = recovery {
                playback.recover(recovery, length);
            }
        }
    }

    /// Plays what this projection says of emotes, doors, knocks, trades and quest turns (#619).
    /// Every cue is something the zone did or a window the viewer has open; the clips never
    /// feed back into it.
    fn social(&mut self, snapshot: &ZoneSnapshot, seconds: f64) {
        for line in &snapshot.chat {
            if let mmorpg_core::ChatMessage::Emote(emote) = line.message {
                let speaker = EntityRef::Player(line.speaker);
                self.gesture(snapshot, speaker, |social| social.emote(emote), seconds);
            }
        }
        for view in &snapshot.doors {
            let was = self.doors.insert(view.door, view.open);
            if was.is_some_and(|was| was != view.open) {
                self.door_moved(snapshot, *view, seconds);
            }
        }
        let viewer = EntityRef::Player(snapshot.viewer_id);
        let npc = self.interaction.npc.map(EntityRef::Npc);
        for event in &snapshot.events {
            let mmorpg_core::ZoneEvent::Error { code, .. } = *event else {
                continue;
            };
            match code {
                // A knock nobody answers (#158) is still a knock.
                mmorpg_core::ErrorCode::NoAnswer => {
                    let knock = |social: imported::SocialClips| (social.door_knock, false);
                    self.gesture(snapshot, viewer, knock, seconds);
                }
                // "Can't help": a vendor closed off-hours, a resident with no new quests at night.
                mmorpg_core::ErrorCode::VendorClosed | mmorpg_core::ErrorCode::NotAtNight => {
                    if let Some(npc) = npc {
                        let shrug = |social: imported::SocialClips| (social.talk_shrug, false);
                        self.gesture(snapshot, npc, shrug, seconds);
                    }
                }
                _ => {}
            }
        }
        self.knocks(snapshot, seconds);
        // The zone completed a trade or a quest while the window was open toward this NPC.
        let copper = snapshot.viewer.copper;
        let traded = self.copper.is_some_and(|copper_was| copper_was != copper);
        self.copper = Some(copper);
        let log = snapshot
            .quests
            .as_ref()
            .map(|sheet| (sheet.completed.len(), sheet.entries.len()));
        let quest_turned = log.is_some() && self.quest_log.is_some() && log != self.quest_log;
        if log.is_some() {
            self.quest_log = log;
        }
        // The quest just added to the log, for a line that points at its objective.
        let entries: BTreeSet<_> = snapshot
            .quests
            .iter()
            .flat_map(|sheet| &sheet.entries)
            .map(|entry| entry.quest.get())
            .collect();
        let accepted = snapshot
            .quests
            .as_ref()
            .and_then(|_| entries.difference(&self.quest_entries).next().copied());
        if snapshot.quests.is_some() {
            self.quest_entries = entries;
        }
        let Some(id) = self.interaction.npc else {
            return;
        };
        let npc = EntityRef::Npc(id);
        if traded && self.content.vendor_stock(id).is_some() {
            let trade = |social: imported::SocialClips| (social.trade, false);
            self.gesture(snapshot, npc, trade, seconds);
            self.gesture(snapshot, viewer, trade, seconds);
        }
        if quest_turned {
            // A line that names where to go points there (#619); any other explains.
            let objective = accepted.and_then(directing_line);
            if let Some(objective) = objective {
                self.directing.insert(npc, objective);
            }
            let line = move |social: imported::SocialClips| {
                let clip = if objective.is_some() {
                    social.talk_direct
                } else {
                    social.talk_explain
                };
                (clip, false)
            };
            self.gesture(snapshot, npc, line, seconds);
        }
    }

    /// Plays the clip `pick` chooses on `entity`, when its model has it; a model without it
    /// shows what it was already doing.
    fn gesture(
        &mut self,
        snapshot: &ZoneSnapshot,
        entity: EntityRef,
        pick: impl Fn(imported::SocialClips) -> (&'static str, bool),
        seconds: f64,
    ) {
        let Some((kind, _, _)) = self.class_of(snapshot, entity) else {
            return;
        };
        let Some((clip, whole)) = kind.clips().social.map(pick) else {
            return;
        };
        if let Some((clip, length)) = self.clip(kind, clip) {
            self.playbacks
                .entry(entity)
                .or_default()
                .gesture(clip, length, whole, seconds);
        }
    }

    /// `door` just changed state: the player or NPC nearest it within reach plays the push or
    /// the pull. The zone projects no opener, so this is the client's best reading of it and
    /// only ever a pose; nobody in reach (a door closing itself) plays nothing.
    fn door_moved(&mut self, snapshot: &ZoneSnapshot, view: mmorpg_core::DoorView, seconds: f64) {
        let Some(door) = self.content.door(view.door).copied() else {
            return;
        };
        let leaf = door.leaf(false).position;
        let distance = |position: [i32; 3]| {
            let [dx, dz] = [
                i64::from(position[0] - leaf[0]),
                i64::from(position[2] - leaf[2]),
            ];
            dx * dx + dz * dz
        };
        let Some(opener) = snapshot
            .entities
            .iter()
            .filter(|record| {
                matches!(record.entity(), EntityRef::Player(_) | EntityRef::Npc(_))
                    && door.within_reach(record.position)
            })
            .min_by_key(|record| (distance(record.position), record.entity()))
        else {
            return;
        };
        // Opening away from the opener pushes; opening toward it, and closing, pulls.
        let swing = door.leaf(true).position;
        let along = i64::from(swing[0] - leaf[0]) * i64::from(leaf[0] - opener.position[0])
            + i64::from(swing[2] - leaf[2]) * i64::from(leaf[2] - opener.position[2]);
        let push = view.open && along > 0;
        let entity = opener.entity();
        self.gesture(
            snapshot,
            entity,
            |social| {
                (
                    if push {
                        social.door_push
                    } else {
                        social.door_pull
                    },
                    false,
                )
            },
            seconds,
        );
    }

    /// A private-home resident projected asleep has begun getting up: a knock woke it (#158).
    /// The viewer plays the knock if it stands at that door; the zone projects no knock itself.
    fn knocks(&mut self, snapshot: &ZoneSnapshot, seconds: f64) {
        let viewer = EntityRef::Player(snapshot.viewer_id);
        let feet = snapshot
            .entities
            .iter()
            .find(|record| record.entity() == viewer)
            .map(|record| record.position);
        let homes = self.content.private_homes().to_vec();
        for home in homes {
            let posture = snapshot
                .entities
                .iter()
                .find(|record| record.entity() == EntityRef::Npc(home.npc))
                .map(|record| record.flags.posture);
            let was = if posture == Some(mmorpg_core::PostureView::Asleep) {
                !self.sleepers.insert(home.npc)
            } else {
                self.sleepers.remove(&home.npc)
            };
            if was
                && posture == Some(mmorpg_core::PostureView::Waking)
                && feet.is_some_and(|feet| {
                    self.content
                        .door(home.door)
                        .is_some_and(|door| door.within_reach(feet))
                })
            {
                let knock = |social: imported::SocialClips| (social.door_knock, false);
                self.gesture(snapshot, viewer, knock, seconds);
            }
        }
    }

    /// The imported model presenting `entity` in `snapshot`, the class whose strikes and casts
    /// it plays and what it carries.
    fn class_of(
        &self,
        snapshot: &ZoneSnapshot,
        entity: EntityRef,
    ) -> Option<(Kind, Option<mmorpg_core::PlayerClass>, Option<Loadout>)> {
        let record = snapshot.entities.iter().find(|e| e.entity() == entity)?;
        let kind = self.imported_kind(entity, record)?;
        let choice = match entity {
            EntityRef::Player(id) if id == snapshot.viewer_id => snapshot.viewer.class,
            EntityRef::Player(_) => ClassChoice::from_appearance(record.appearance),
            _ => None,
        };
        let resident = self.resident(entity, record);
        let class = choice
            .map(|choice| choice.class)
            .or_else(|| resident.and_then(Resident::strike_class));
        Some((
            kind,
            class,
            carried(entity, resident, choice, &record.flags),
        ))
    }

    /// `clip` and its length, when the model has it.
    fn clip(&self, kind: Kind, clip: &'static str) -> Option<(&'static str, f32)> {
        let length = self.duration(kind, clip);
        (length > 0.).then_some((clip, length))
    }

    /// Whether `entity` shows Rapid Fire's haste at `seconds` (#607): the viewer's from its
    /// projected auras, anyone else's from the hastes the client saw applied.
    fn hasted(&self, snapshot: &ZoneSnapshot, entity: EntityRef, seconds: f64) -> bool {
        let rapid = |auras: &[mmorpg_core::AuraView]| {
            auras
                .iter()
                .any(|aura| aura.ability == mmorpg_core::ability::ids::RAPID_FIRE)
        };
        (entity == EntityRef::Player(snapshot.viewer_id) && rapid(&snapshot.auras))
            || self
                .hastes
                .get(&entity)
                .is_some_and(|&until| seconds < until)
    }

    /// The clip an accepted attack or ability plays, and what a throw draws (#603): a dagger
    /// clip the model has ([`Kind::dagger_strike`]), a caster, staff or mace clip it has
    /// ([`Kind::caster_strike`], #609; `ally` when the ability lands on another player), else
    /// the authored strike ([`Kind::strike`]) or, for a bow or crossbow shot, the authored
    /// ranged clip that replaces its release ([`Kind::ranged_strike`], #607), else the model's
    /// attack.
    #[allow(clippy::too_many_arguments)]
    fn strike_clip(
        &self,
        kind: Kind,
        class: Option<mmorpg_core::PlayerClass>,
        loadout: Option<Loadout>,
        ability: Option<AbilityId>,
        aim: Option<StrikeAim>,
        ally: bool,
        swing: u32,
        hasted: bool,
    ) -> (&'static str, Option<imported::Throwable>) {
        if let Some(dagger) = kind
            .dagger_strike(loadout, ability, swing)
            .filter(|&(clip, _)| self.duration(kind, clip) > 0.)
        {
            return dagger;
        }
        if let Some(caster) = kind
            .caster_strike(loadout, ability, ally, swing)
            .filter(|&clip| self.duration(kind, clip) > 0.)
        {
            return (caster, None);
        }
        // A directed Heroic Strike plays the strike table's clip for its aim (#1802): the
        // arcade-cleave clip once the bundle has it, else its stand-in.
        if ability == Some(mmorpg_core::ability::ids::HEROIC_STRIKE)
            && kind.clips().sword.is_some()
            && let Some(aim) = aim
            && let Some(clip) = mmorpg_core::directed_row(aim)
                .clips
                .into_iter()
                .find(|&clip| self.duration(kind, clip) > 0.)
        {
            return (clip, None);
        }
        let clip = kind.strike(class, ability, aim);
        if kind
            .clips()
            .strikes
            .is_some_and(|strikes| strikes.bow == clip)
            && let Some(ranged) = kind
                .ranged_strike(loadout, ability, hasted)
                .filter(|&ranged| self.duration(kind, ranged) > 0.)
        {
            return (ranged, None);
        }
        if self.duration(kind, clip) > 0. {
            (clip, None)
        } else {
            (kind.clips().attack, None)
        }
    }

    /// Where a wind-up of `clip` holds (#582): from its `humanoid-clips` contact once the client
    /// has read it.
    fn windup(&self, kind: Kind, clip: &str) -> f32 {
        #[allow(clippy::cast_possible_truncation)]
        let contact = self
            .motions
            .get(&kind)
            .and_then(|motions| motions.get(clip))
            .and_then(|motion| motion.contact)
            .map(|contact| contact as f32);
        let slash = kind.clips().sword.is_some_and(|sword| sword.is_slash(clip));
        imported::windup_seconds(self.duration(kind, clip), contact, slash)
    }

    /// The slash an ordinary swing of `source` at `target` shows (#582), from the projection
    /// alone: toward the side the target stands on from the swinger's facing, at the height
    /// band ([`mmorpg_core::lane_of`]) of the target's middle above the swinger's feet. A swing
    /// that covered nobody slashes level, forehand and backhand in turn.
    fn swing_aim(
        &mut self,
        snapshot: &ZoneSnapshot,
        source: EntityRef,
        target: Option<EntityRef>,
    ) -> StrikeAim {
        let record = |entity: EntityRef| snapshot.entities.iter().find(|e| e.entity() == entity);
        let (Some(from), Some(to)) = (record(source), target.and_then(record)) else {
            self.whiffs = self.whiffs.wrapping_add(1);
            let side = if self.whiffs % 2 == 1 {
                StrikeSide::Left
            } else {
                StrikeSide::Right
            };
            return StrikeAim::new(side, StrikeHeight::Middle);
        };
        let dx = f64::from(to.position[0] - from.position[0]);
        let dz = f64::from(to.position[2] - from.position[2]);
        // Yaw 0 faces +Z and grows toward +X (`mmorpg_core::trig::direction`); the figure's
        // left is the larger yaw.
        let facing = f64::from(from.facing) / 65536. * std::f64::consts::TAU;
        let off = (dx.atan2(dz) - facing + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        let side = if dx.hypot(dz) < 1. || off.abs() <= SLASH_SIDE_RADIANS {
            StrikeSide::Centre
        } else if off > 0. {
            StrikeSide::Left
        } else {
            StrikeSide::Right
        };
        #[allow(clippy::cast_possible_truncation)]
        let feet =
            from.position[1] - (self.half(source, from)[1] * UNITS_PER_METRE as f32).round() as i32;
        StrikeAim::new(side, mmorpg_core::lane_of(to.position[1] - feet))
    }

    /// `entity` reacts to a blow the zone resolved (#538), when its model has the reaction.
    /// Shows `source`'s timed swing (#679) of `strike` fitted to the zone's phases: the slash
    /// winds up to its held peak during the `[startup, active]` ticks' startup and swings
    /// through from the active phase. The viewer's own prepared wind-up continues into it.
    fn timed_swing(
        &mut self,
        snapshot: &ZoneSnapshot,
        viewer: EntityRef,
        source: EntityRef,
        (ability, aim, facing): (AbilityId, StrikeAim, u16),
        [startup, active]: [u8; 2],
        seconds: f64,
    ) {
        if source == viewer
            && self
                .preparation
                .is_some_and(|preparation| preparation.ability == ability)
        {
            self.preparation = None;
        }
        let Some((kind, class, loadout)) = self.class_of(snapshot, source) else {
            return;
        };
        let swing = self.playbacks.get(&source).map_or(0, Playback::swings);
        let (clip, _) = self.strike_clip(
            kind,
            class,
            loadout,
            Some(ability),
            Some(aim),
            false,
            swing,
            false,
        );
        let duration = self.duration(kind, clip);
        let region = kind.strike_region(clip);
        let tick = 1. / f32::from(mmorpg_core::TICK_HZ);
        let wind_up = f32::from(startup) * tick;
        // The clip's contact frame meets the zone's contact tick (#1802): the tick whose share of
        // the measured slash holds its contact frame, so the drawn blade is where the zone
        // tests it.
        let contact = f32::from(mmorpg_core::swing_contact_ticks(
            u16::from(startup),
            u16::from(active),
        )) * tick;
        let authored = self.directed_contact(kind, clip, aim);
        self.playbacks.entry(source).or_default().melee(
            clip,
            duration,
            region,
            imported::Melee {
                fit: authored.map(|authored| imported::Fit::new(authored, contact)),
                land: None,
                settle: None,
            },
            seconds,
        );
        self.timed_swings
            .retain(|_, swing| swing.until() >= seconds);
        self.timed_swings.insert(
            source,
            sword::Swing {
                aim,
                facing,
                began: seconds,
                startup: f64::from(wind_up),
                active: f64::from(active) * f64::from(tick),
                contact: f64::from(contact),
            },
        );
    }

    /// Where a directed strike's `clip` makes contact, in seconds into it (#1802): its recorded
    /// `strike.contactSeconds`, else, for the strike table's stand-in, the row's own contact
    /// (the stand-ins record only their hand's fastest frame), else its recorded contact.
    fn directed_contact(&self, kind: Kind, clip: &str, aim: StrikeAim) -> Option<f32> {
        let motion = self
            .motions
            .get(&kind)
            .and_then(|motions| motions.get(clip));
        #[allow(clippy::cast_possible_truncation)]
        let marked = motion
            .and_then(|motion| motion.strike.as_ref())
            .and_then(|marks| marks.contact)
            .map(|contact| contact as f32);
        let row = mmorpg_core::directed_row(aim);
        #[allow(clippy::cast_possible_truncation)]
        marked
            .or_else(|| {
                row.stand_in_contact_seconds
                    .filter(|_| row.clips[1] == clip)
            })
            .or_else(|| motion.and_then(|motion| motion.contact).map(|c| c as f32))
    }

    /// Plays the zone's hit reactions (#1627) as this projection carries them: a unit whose
    /// reaction is new, or started over (fewer ticks since its blow than last projected), plays
    /// its clip from the blow's tick, so every viewer shows the same reaction at the same point.
    /// A predicted flinch (Atlas 5.9.i1514) the zone confirms as a flinch carries on.
    fn projected_reactions(&mut self, snapshot: &ZoneSnapshot, seconds: f64) {
        let tick = 1. / f64::from(mmorpg_core::TICK_HZ);
        let mut seen = BTreeMap::new();
        for record in &snapshot.entities {
            let entity = record.entity();
            let Some(view) = record.flags.reaction else {
                continue;
            };
            seen.insert(entity, (view.reaction, view.elapsed));
            if self
                .reactions
                .get(&entity)
                .is_some_and(|&(reaction, elapsed)| {
                    reaction == view.reaction && view.elapsed >= elapsed
                })
            {
                continue;
            }
            let flinch = matches!(
                view.reaction,
                HitReaction::FlinchLeft | HitReaction::FlinchRight
            );
            if let Some((unit, at)) = self.provisional_flinch
                && unit == entity
            {
                self.provisional_flinch = None;
                if flinch && seconds - at < 0.5 {
                    continue;
                }
            }
            let reaction = match view.reaction {
                HitReaction::FlinchLeft | HitReaction::FlinchRight => Reaction::Chest,
                HitReaction::Stagger => Reaction::Head,
                HitReaction::Knockback => Reaction::Knockback,
                HitReaction::Shove => Reaction::Shove,
            };
            let began = seconds - f64::from(view.elapsed) * tick;
            // A stagger or a fall cut the unit's swing short in the zone (#1627).
            if view.reaction.interrupts() {
                self.timed_swings.remove(&entity);
            }
            self.react_as(snapshot, entity, (reaction, Some(view.reaction)), began);
        }
        self.reactions = seen;
    }

    fn react(
        &mut self,
        snapshot: &ZoneSnapshot,
        entity: EntityRef,
        reaction: Reaction,
        seconds: f64,
    ) {
        self.react_as(snapshot, entity, (reaction, None), seconds);
    }

    /// `entity` reacts with `reaction` from `seconds`, as the zone's `hit` (#1627) when it says
    /// which: for as long as the zone runs it.
    fn react_as(
        &mut self,
        snapshot: &ZoneSnapshot,
        entity: EntityRef,
        (reaction, hit): (Reaction, Option<HitReaction>),
        seconds: f64,
    ) {
        let Some((kind, _, _)) = self.class_of(snapshot, entity) else {
            return;
        };
        // A shield-bearer's guard (#953) takes a blocked blow on the shield and staggers when a
        // blow gets past it.
        let guarding = snapshot
            .entities
            .iter()
            .find(|record| record.entity() == entity)
            .is_some_and(|record| shield_guards(self.resident(entity, record), record));
        let shield = kind
            .clips()
            .sword
            .filter(|_| guarding)
            .and_then(|sword| match reaction {
                Reaction::Block => Some(sword.shield_impact),
                Reaction::Chest | Reaction::Head => Some(sword.shield_stagger),
                _ => None,
            })
            .and_then(|clip| self.clip(kind, clip));
        // An ordinary hit flinches to the side the zone says (#1627), else left and right in
        // turn, and a critical one staggers back, where the model has the light and heavy hits
        // (#885).
        let varied = kind
            .clips()
            .reactions
            .and_then(|clips| match (reaction, hit) {
                (_, Some(HitReaction::FlinchLeft)) => Some(clips.light[0]),
                (_, Some(HitReaction::FlinchRight)) => Some(clips.light[1]),
                (Reaction::Chest, _) => {
                    self.hits = self.hits.wrapping_add(1);
                    Some(clips.light[usize::from(self.hits.is_multiple_of(2))])
                }
                (Reaction::Head, _) => Some(clips.heavy),
                _ => None,
            });
        let Some((clip, length)) = shield
            .or_else(|| varied.and_then(|clip| self.clip(kind, clip)))
            .or_else(|| {
                kind.reaction(reaction)
                    .and_then(|clip| self.clip(kind, clip))
            })
        else {
            return;
        };
        // The zone's reaction runs no longer than the zone runs it (#1627), which is measured
        // from this clip's length, a beast's its own (#1672).
        let length = hit.map_or(length, |hit| {
            length.min(f32::from(hit.ticks(kind.body_plan())) / f32::from(mmorpg_core::TICK_HZ))
        });
        self.playbacks
            .entry(entity)
            .or_default()
            .react(reaction, clip, length, seconds);
    }

    /// A beast `source` began its `attack` (#889): its `Attack_A` or `Attack_B` from the start,
    /// whose authored bite is the zone's contact, so the wind-up shows before the blow lands. A
    /// lynx's pounce (#989) goes on from its wind-up through its lunge, landing on the zone's
    /// contact, and its recovery.
    fn creature_attack(
        &mut self,
        snapshot: &ZoneSnapshot,
        source: EntityRef,
        attack: mmorpg_core::CreatureAttack,
        seconds: f64,
    ) {
        let Some((kind, _, _)) = self.class_of(snapshot, source) else {
            return;
        };
        let clips = kind.clips();
        let clip = clips
            .bites
            .map(|bites| bites.attacks[usize::from(attack.code())])
            .filter(|&clip| self.duration(kind, clip) > 0.)
            .unwrap_or(clips.attack);
        let duration = self.duration(kind, clip);
        let follow = clips
            .bites
            .and_then(|bites| bites.follow)
            .map(|(then, last)| {
                (
                    (then, self.duration(kind, then)),
                    last.map_or(("", 0.), |last| (last, self.duration(kind, last))),
                )
            });
        let playback = self.playbacks.entry(source).or_default();
        playback.strike(clip, duration, Region::Whole, seconds);
        // A stag's charge (#997) follows its alert with `Attack_A` alone, which holds its own
        // recovery: a zero-length last clip adds none.
        if let Some((then, last)) = follow {
            playback.recover_through(then, last);
            // A badger's bite (#998) lands on its schedule whatever hitstop held its claw.
            if kind.flurries() {
                playback.flurry();
            }
        }
        playback.swung();
    }

    /// Beasts that start a fight turn alert (#889): a creature seen out of combat plays its
    /// alert once its projection says it fights, where its model has one.
    fn alert(&mut self, snapshot: &ZoneSnapshot, seconds: f64) {
        for record in &snapshot.entities {
            let entity = record.entity();
            if entity.kind() != EntityKind::Creature || record.flags.dead {
                self.calm.remove(&entity);
                continue;
            }
            if !record.flags.in_combat {
                self.calm.insert(entity);
                continue;
            }
            if !self.calm.remove(&entity) {
                continue;
            }
            let Some(kind) = self.imported_kind(entity, record) else {
                continue;
            };
            let Some((clip, length)) = kind
                .clips()
                .bites
                .and_then(|bites| self.clip(kind, bites.alert))
            else {
                continue;
            };
            self.playbacks
                .entry(entity)
                .or_default()
                .gesture(clip, length, true, seconds);
        }
    }

    /// The zone confirmed a blow by `source` on `target` (#900). When `source` is swinging a
    /// strike, both hold a hitstop scaled by the weapon's weight, the target recoils away from
    /// the blow and a viewer that struck or took it feels a camera kick. Spells and missiles,
    /// which no swing delivers, show none of it.
    fn impact(
        &mut self,
        snapshot: &ZoneSnapshot,
        viewer: EntityRef,
        [source, target]: [EntityRef; 2],
        seconds: f64,
    ) {
        let Some(clip) = self
            .playbacks
            .get(&source)
            .and_then(|playback| playback.striking(seconds))
        else {
            return;
        };
        let at = |entity: EntityRef| {
            snapshot
                .entities
                .iter()
                .find(|record| record.entity() == entity)
                .map(|record| self.rendered(record.position).map(f64::from))
        };
        let away = at(source)
            .zip(at(target))
            .and_then(|(from, to)| contact::away(from, to))
            .unwrap_or_default();
        let impact = contact::Impact {
            started: seconds,
            weight: contact::weight(clip),
            away,
        };
        for unit in [source, target] {
            self.playbacks
                .entry(unit)
                .or_default()
                .hitstop(impact.hitstop(), seconds);
        }
        self.recoils.insert(target, impact);
        if viewer == source || viewer == target {
            self.kick = Some(impact);
        }
    }

    /// `source` began a basic strike (#885): its family's clip for the strike, its wind-up
    /// fitted so the authored contact frame meets the zone's contact `contact` ticks from now
    /// (#900, [`imported::Fit`]); a jumping strike lands on touchdown, which its clip shows.
    fn melee_strike(
        &mut self,
        snapshot: &ZoneSnapshot,
        source: EntityRef,
        (family, variant): (mmorpg_core::WeaponFamily, mmorpg_core::StrikeVariant),
        (contact, aim): (u16, Option<i16>),
        seconds: f64,
    ) {
        let Some((kind, _, loadout)) = self.class_of(snapshot, source) else {
            return;
        };
        // A great weapon's running strike (#1073) moves the whole body from its carrying run.
        let great = loadout
            .and_then(Loadout::great_weapon)
            .filter(|_| variant == mmorpg_core::StrikeVariant::Running)
            .filter(|great| self.duration(kind, great.run_strike()) > 0.);
        let (clip, region) = great
            .map(|great| (great.run_strike(), Region::Whole))
            .or_else(|| kind.melee_strike(family, variant, |clip| self.duration(kind, clip) > 0.))
            .filter(|&(clip, _)| self.duration(kind, clip) > 0.)
            .unwrap_or_else(|| {
                let attack = kind.clips().attack;
                (attack, kind.strike_region(attack))
            });
        let duration = self.duration(kind, clip);
        // The strike bends as the zone aims its slash: at the camera's aim it was pressed with
        // (#1319), else toward what it meets (#1315).
        let pitch = match aim {
            Some(aim) => strike_aim::radians(aim),
            None => strike_aim::aim_of(snapshot, source, (family, variant), |unit| {
                #[allow(clippy::cast_possible_truncation)]
                let half = (f64::from(self.half(unit.entity(), unit)[1])
                    * f64::from(UNITS_PER_METRE))
                .round() as i32;
                half
            }),
        };
        let pitch = if variant == mmorpg_core::StrikeVariant::Jumping {
            0.
        } else {
            pitch
        };
        let reaches = seconds + f64::from(contact) / f64::from(mmorpg_core::TICK_HZ);
        self.aims
            .insert(source, strike_aim::StrikeAim::new(pitch, seconds, reaches));
        let motion = self
            .motions
            .get(&kind)
            .and_then(|motions| motions.get(clip));
        #[allow(clippy::cast_possible_truncation)]
        let authored = motion.and_then(|motion| motion.contact).map(|c| c as f32);
        #[allow(clippy::cast_possible_truncation)]
        let land = motion
            .and_then(|motion| motion.strike.as_ref())
            .and_then(|marks| marks.land)
            .map(|land| land as f32);
        let zone = f32::from(contact) / f32::from(mmorpg_core::TICK_HZ);
        // A jumping strike's contact is its touchdown: it holds the touchdown frame until the
        // unit lands instead (#900). A running or jumping strike settles into the family guard.
        let jumping = variant == mmorpg_core::StrikeVariant::Jumping;
        let moving = jumping || variant == mmorpg_core::StrikeVariant::Running;
        let melee = imported::Melee {
            fit: authored
                .filter(|_| !jumping)
                .map(|authored| imported::Fit::new(authored, zone)),
            land: land.filter(|_| jumping),
            settle: great
                .map(|_| imported::GREAT_WEAPON_GUARD)
                .filter(|&guard| self.duration(kind, guard) > 0.)
                .or_else(|| imported::family_guard(family))
                .filter(|_| moving),
        };
        let playback = self.playbacks.entry(source).or_default();
        playback.melee(clip, duration, region, melee, seconds);
        playback.swung();
    }

    /// `entity` began a cast or channel of `ticks` (#538): it draws and holds its bow, aims its
    /// crossbow (#607) or raises and holds a spell, when its model has the hold. A Crude
    /// Bandage wraps the forearm through the cast (#603).
    fn cast(
        &mut self,
        snapshot: &ZoneSnapshot,
        entity: EntityRef,
        ability: AbilityId,
        ticks: u16,
        seconds: f64,
    ) {
        let Some((kind, class, loadout)) = self.class_of(snapshot, entity) else {
            return;
        };
        #[allow(clippy::cast_possible_truncation)]
        let length = (f64::from(ticks) / f64::from(mmorpg_core::TICK_HZ)) as f32;
        // A signaler (#952) puts the horn to its lips, then calls until the cast resolves.
        if ability == mmorpg_core::ability::ids::SIGNAL_HORN {
            if let Some((call, _)) = self.clip(kind, signal::CALL) {
                let start = self.clip(kind, signal::START);
                self.playbacks.entry(entity).or_default().cast(
                    start,
                    (call, true),
                    Region::Whole,
                    length,
                    seconds,
                );
            }
            self.horns.insert(entity, signal::Horn::Calling);
            return;
        }
        if ability == mmorpg_core::ability::ids::CRUDE_BANDAGE
            && let Some((bandage, _)) = kind
                .clips()
                .dagger
                .and_then(|dagger| self.clip(kind, dagger.bandage))
        {
            self.playbacks.entry(entity).or_default().cast(
                None,
                (bandage, true),
                Region::Upper,
                length,
                seconds,
            );
            return;
        }
        // A caster holds the charge or loops the channel (#609); Raise Skeleton kneels from the
        // cast's start, and Call Companion whistles after the charge, ending with the cast.
        if let Some(style) = kind
            .cast_style(ability)
            .filter(|style| self.duration(kind, style.first()) > 0.)
        {
            let (enter, then) = match style {
                imported::CastStyle::Charge(clip) | imported::CastStyle::Channel(clip) => {
                    (None, (clip, true))
                }
                imported::CastStyle::Whole(clip) => (None, (clip, false)),
                imported::CastStyle::Finish(charge, finish) => match self.clip(kind, finish) {
                    Some((finish, call)) => {
                        (Some((charge, (length - call).max(0.))), (finish, false))
                    }
                    None => (None, (charge, true)),
                },
            };
            self.playbacks.entry(entity).or_default().cast(
                enter,
                then,
                kind.strike_region(style.first()),
                length,
                seconds,
            );
            return;
        }
        // The ogre's stomp (#1704) winds its clip up to the foot's landing and holds it there
        // until the zone resolves the stomp, which swings on from the hold.
        if let Some((stomp, landing)) = kind
            .stomp()
            .filter(|_| ability == mmorpg_core::ability::ids::STOMP)
            && let Some((clip, duration)) = self.clip(kind, stomp)
        {
            self.playbacks.entry(entity).or_default().wind_up(
                clip,
                duration,
                landing,
                kind.strike_region(clip),
                length,
                seconds,
            );
            return;
        }
        // A cast that resolves into an authored sword strike (the Redbrand whirl and smash,
        // #582) winds that strike up and holds it until the zone resolves it.
        let strike = kind.strike(class, Some(ability), None);
        if let Some(sword) = kind.clips().sword
            && sword.region(strike).is_some()
            && let Some((clip, duration)) = self.clip(kind, strike)
        {
            let hold = self.windup(kind, clip);
            self.playbacks.entry(entity).or_default().wind_up(
                clip,
                duration,
                hold,
                kind.strike_region(clip),
                length,
                seconds,
            );
            return;
        }
        let Some(cycle) = kind.cast(class, loadout) else {
            return;
        };
        let Some((hold, _)) = self.clip(kind, cycle.hold) else {
            return;
        };
        // A crossbowman's cast only holds its aim (#607).
        let enter = self
            .clip(kind, cycle.enter)
            .filter(|&(enter, _)| enter != hold);
        let region = if cycle.footwork {
            Region::Footwork
        } else {
            Region::Upper
        };
        self.playbacks.entry(entity).or_default().cast(
            enter,
            (hold, true),
            region,
            length,
            seconds,
        );
    }

    /// Half extents in metres of a unit's body.
    #[must_use]
    pub fn half(&self, entity: EntityRef, record: &EntitySnapshot) -> [f32; 3] {
        let character = position_f32(PLAYER_HALF_EXTENTS_UNITS);
        match entity {
            EntityRef::Creature(_) => self
                .content
                .creature_template(CreatureTemplateId::new(record.appearance))
                .map_or(character, |template| {
                    position_f32(template.body_half_extents(record.facing))
                }),
            EntityRef::Minion(_) => position_f32(mmorpg_core::minion_half_extents(
                mmorpg_core::minion_ability(record.appearance),
            )),
            EntityRef::Player(_) | EntityRef::Npc(_) => character,
        }
    }

    /// Metres, lifted by the presentation relief under the unit.
    #[must_use]
    pub fn rendered(&self, position: [i32; 3]) -> [f32; 3] {
        rendered_on(&self.scenery, position)
    }

    /// The Interact cue's ring on a static object (#1649): at its authored base, or on the ground
    /// there, raised by the drawn relief as the object's art is.
    fn spot_cue(&mut self, draws: &mut Vec<Draw>) {
        let Some(cue) = self.interaction_cue else {
            return;
        };
        let mmorpg_client_model::interaction::Anchor::Spot { at, height, radius } = cue.anchor
        else {
            return;
        };
        let y = height.unwrap_or_else(|| self.scenery.ground_at(at[0], at[1]));
        let base = self.rendered([at[0], y, at[1]]).map(f64::from);
        draws.push(interaction_cue::ring(
            &mut self.resources,
            cue,
            base,
            interaction_cue::spot_radius(radius),
        ));
    }

    fn duration(&self, kind: Kind, clip: &str) -> f32 {
        self.durations
            .get(&(kind, clip.to_owned()))
            .copied()
            .unwrap_or(0.)
    }

    /// The viewer's pose and turn from what its windows and the projection say (#619), and the
    /// drawn-root offset for a resident asleep at its bed. A kneel needs a projected corpse
    /// within the zone's reach; a pointing viewer turns toward its target.
    fn social_cues(
        &self,
        snapshot: &ZoneSnapshot,
        unit: &SampledUnit,
        entity: EntityRef,
        yaw: f64,
    ) -> (Option<imported::Posture>, Option<f64>, Option<[f64; 2]>) {
        let here = unit.record.position;
        let turn_to = |target: [i32; 3]| {
            let [dx, dz] = [
                f64::from(target[0] - here[0]),
                f64::from(target[2] - here[2]),
            ];
            let turn = dx.atan2(dz) - yaw;
            (turn + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
        };
        // The zone's own posture (#619): a sitter's seat follows from where it stands, and a
        // chair's drawn feet stand off the body's spot; a ground sit stays put.
        match unit.record.flags.posture {
            mmorpg_core::PostureView::Sitting => {
                return match self.content.seat_at([here[0], here[2]]) {
                    Some(seat) => (
                        Some(imported::Posture::SitChair),
                        None,
                        Some([
                            metres(seat.root[0] - seat.stand[0]),
                            metres(seat.root[1] - seat.stand[1]),
                        ]),
                    ),
                    None => (Some(imported::Posture::SitGround), None, None),
                };
            }
            mmorpg_core::PostureView::Asleep | mmorpg_core::PostureView::Waking => {
                if let EntityRef::Npc(npc) = entity
                    && let Some(bed) = bed_of(npc)
                {
                    let posture = if unit.record.flags.posture == mmorpg_core::PostureView::Waking {
                        imported::Posture::Waking
                    } else {
                        imported::Posture::Sleep
                    };
                    return (Some(posture), Some(std::f64::consts::PI), Some(bed));
                }
                return (None, None, None);
            }
            // A hunter on its outing (#991) stands and walks as ever; its chore shows how it went.
            mmorpg_core::PostureView::Free
            | mmorpg_core::PostureView::Hunting
            | mmorpg_core::PostureView::Carrying
            | mmorpg_core::PostureView::Hurt
            | mmorpg_core::PostureView::Hauling => {}
        }
        if entity == EntityRef::Player(self.player_id) {
            let corpse = snapshot
                .loot
                .filter(|_| self.interaction.loot_window)
                .and_then(|loot| {
                    let corpse = EntityRef::Creature(loot.claim.creature);
                    snapshot
                        .entities
                        .iter()
                        .find(|record| record.entity() == corpse)
                })
                .filter(|record| {
                    let [dx, dz] = [
                        i64::from(record.position[0] - here[0]),
                        i64::from(record.position[2] - here[2]),
                    ];
                    dx * dx + dz * dz <= i64::from(mmorpg_core::LOOT_REACH_UNITS).pow(2)
                });
            if let Some(corpse) = corpse {
                return (
                    Some(imported::Posture::Loot),
                    Some(turn_to(corpse.position)),
                    None,
                );
            }
            let target = snapshot.viewer.target.and_then(|target| {
                snapshot
                    .entities
                    .iter()
                    .find(|record| record.entity() == target)
            });
            return (None, target.map(|target| turn_to(target.position)), None);
        }
        // An NPC pointing out an objective turns so its left arm reaches toward it (#619).
        let face = self
            .directing
            .get(&entity)
            .map(|&[x, z]| turn_to([x, 0, z]) - std::f64::consts::FRAC_PI_2);
        (None, face, None)
    }

    /// The livestock among `units` (#1019), posed as farm animals ([`crate::livestock`]): both clients
    /// draw these with their ambient animals' art, since [`Self::frame`] draws no figure for them.
    #[must_use]
    pub fn livestock(
        &self,
        units: &[SampledUnit],
        seconds: f64,
        animate: bool,
    ) -> Vec<crate::ambient::Pose> {
        crate::livestock::poses(&self.content, &self.scenery, units, seconds, animate)
    }

    /// Every unit draw for one frame, except the imported models' skinned bodies.
    pub fn frame(&mut self, input: &FrameInput<'_>) -> UnitFrame {
        let units = self.raise_and_crumble(input);
        let input = &FrameInput {
            units: &units,
            ..*input
        };
        let snapshot = input.snapshot;
        let reduced = input.reduced_motion;
        let seconds = input.seconds;
        self.forget_absent(input);
        let eye = input
            .units
            .iter()
            .find(|unit| unit.record.entity() == EntityRef::Player(self.player_id))
            .map(|unit| unit.centre);
        let action = if reduced {
            None
        } else {
            self.effects.action(snapshot, seconds)
        };
        let mut out = UnitFrame::default();
        let mut anchors = BTreeMap::new();
        let foes: BTreeMap<_, _> = snapshot
            .foe_poses
            .iter()
            .filter_map(|pose| {
                let unit = snapshot.entities.get(usize::from(pose.index))?;
                Some((unit.entity(), pose))
            })
            .collect();
        for unit in input.units {
            let entity = unit.record.entity();
            let foe = foes.get(&entity).copied();
            // Livestock (#1019) is drawn as a farm animal ([`crate::livestock`]), not a figure.
            if crate::livestock::is_livestock(&self.content, entity) {
                continue;
            }
            let Stance {
                half,
                feet,
                viewer,
                sweep,
                yaw,
                bar_y,
            } = self.stance(input, unit);
            // A confirmed blow's recoil (#900) pushes the drawn body back a moment.
            let recoil = self
                .recoils
                .get(&entity)
                .filter(|_| !reduced)
                .map_or([0.; 3], |impact| impact.recoil(seconds));
            let root = Frame {
                p: std::array::from_fn(|axis| feet[axis] + recoil[axis]),
                q: qa(1, yaw),
            };
            anchors.insert(
                entity,
                effects::Anchor {
                    feet,
                    centre: f64::from(unit.centre[1]),
                    yaw,
                    channel: self.channel_origins.get(&entity).copied(),
                    strike_pitch: self.aims.get(&entity).map(strike_aim::StrikeAim::pitch),
                },
            );
            // The projected velocity is in units per tick; the animators read metres per second
            // (#515: a fixed 30 Hz scale halved every speed once the zone ran at 60 Hz).
            let v = unit.record.velocity.map(velocity_metres_per_second);
            let loc = self.animators.entry(entity).or_default().update(
                [feet[0], feet[2]],
                yaw,
                v,
                input.dt,
                reduced,
            );
            let id = unit_id(entity, unit.record.id);
            let dead = unit.record.flags.dead;
            let start = out.draws.len();
            let art = self.art(entity, &unit.record);
            let drawable = art.filter(|&model| self.drawable(entity, model));
            let awaited = art.is_some() && drawable.is_none();
            if let Some((kind, resident)) = drawable {
                // Only the viewer's guard is projected; the shield rises once the zone's guard
                // protects (#156, #384), not while slash or landing recovery holds it back.
                // The raised shield shows the guard's lane (#582).
                let guard = snapshot
                    .viewer
                    .guard
                    .raised
                    .filter(|_| viewer && snapshot.viewer.guard.protecting);
                // A stun reels the unit (#582): the viewer's and its target's from their
                // projected auras, anyone else's from the stuns the client saw applied.
                let stunned = {
                    let reeling = |auras: &[mmorpg_core::AuraView]| {
                        auras
                            .iter()
                            .any(|aura| aura.kind == mmorpg_core::AuraKind::Stun)
                    };
                    if viewer {
                        reeling(&snapshot.auras)
                    } else if snapshot.viewer.target == Some(entity) {
                        reeling(&snapshot.target_detail.auras)
                    } else {
                        self.stuns
                            .get(&entity)
                            .is_some_and(|&until| seconds < until)
                    }
                };
                // A root holds the unit (#956) by the same projected auras, or else the roots
                // the client saw the zone apply.
                let rooted = {
                    let held = |auras: &[mmorpg_core::AuraView]| {
                        auras.iter().find_map(|aura| {
                            effects::Condition::of(aura.ability).filter(|c| c.roots())
                        })
                    };
                    if dead {
                        None
                    } else if viewer {
                        held(&snapshot.auras)
                    } else if snapshot.viewer.target == Some(entity) {
                        held(&snapshot.target_detail.auras)
                    } else {
                        self.effects.rooted(entity, seconds)
                    }
                };
                // Swimmers (#274) wade, tread, stroke, dive and surface with the authored swim
                // clips and lean into the stroke (Atlas 6.6.41). The mode is the zone's, from the
                // projected position and the content's water volumes.
                let water = if matches!(entity, EntityRef::Player(_)) {
                    mmorpg_core::WaterMode::of_player(self.content.waters(), unit.record.position)
                } else {
                    mmorpg_core::WaterMode::Dry
                };
                // Climbers and mantlers (#490) play the authored climb, ladder, rope and mantle
                // clips the projection's traversal picks (#500), facing the face (the zone
                // projects the wall's yaw); a roller (#516) plays its authored roll clip.
                let traversal = unit.record.flags.traversal;
                let rolling = traversal == mmorpg_core::TraversalView::Rolling;
                let (speed, vertical) = (loc.forward.hypot(loc.right), loc.vertical);
                let motions = self.motions.get(&kind);
                // The viewer's class is the zone's, so a review scenario's character carries its
                // own class weapons and outfit whatever the page has selected (#503).
                let class = if viewer {
                    snapshot.viewer.class.or(input.viewer.choice)
                } else {
                    ClassChoice::from_appearance(unit.record.appearance)
                };
                // A Druid in wolf form (#957) is the wolf: no weapons, outfit or headwear.
                let shifted = matches!(entity, EntityRef::Player(_)) && kind == Kind::Wolf;
                // A beast creature's gait keeps its gait clock (#1692), as the zone's volumes do,
                // and so does a raised skeleton's (#1724).
                let beast = match entity {
                    EntityRef::Creature(_) => !matches!(
                        kind.body_plan(),
                        mmorpg_core::hurt::BodyPlan::Humanoid | mmorpg_core::hurt::BodyPlan::Dummy
                    ),
                    EntityRef::Minion(_) => {
                        kind.body_plan() == mmorpg_core::hurt::BodyPlan::Skeleton
                    }
                    _ => false,
                };
                let loadout =
                    carried(entity, resident, class, &unit.record.flags).filter(|_| !shifted);
                if viewer {
                    let wind_up = self.preparation.map(|preparation| {
                        let class = snapshot.viewer.class.map(|choice| choice.class);
                        let swing = self.playbacks.get(&entity).map_or(0, Playback::swings);
                        let hasted = self.hasted(snapshot, entity, seconds);
                        let (clip, item) = self.strike_clip(
                            kind,
                            class,
                            loadout,
                            Some(preparation.ability),
                            preparation.aim,
                            false,
                            swing,
                            hasted,
                        );
                        // Aimed Shot and Piercing Shot wind up with the power draw and hold it
                        // drawn (#607); every other bow shot winds up aiming (#538).
                        let release = kind.clips().bow.map(|bow| bow.release);
                        if let Some(draw) = kind
                            .power_draw(preparation.ability)
                            .filter(|_| release == Some(clip))
                            .filter(|&draw| self.duration(kind, draw) > 0.)
                        {
                            return (draw, self.duration(kind, draw), item, preparation.pressed);
                        }
                        let aim = kind
                            .cycle_of(clip)
                            .and_then(|cycle| cycle.aim)
                            .filter(|&aim| self.duration(kind, aim) > 0.);
                        let clip = aim.unwrap_or(clip);
                        (clip, self.windup(kind, clip), item, preparation.pressed)
                    });
                    let playback = self.playbacks.entry(entity).or_default();
                    match wind_up {
                        Some((clip, hold, item, pressed)) => {
                            playback.prepare(clip, hold, item, pressed);
                        }
                        None => playback.abandon(),
                    }
                }
                // On a ladder (#621) the hands hold its rungs: holding still, the drawn body
                // eases up or down (at most half a rung) until the hold's grip meets them;
                // climbing, the loop's phase follows the rung grid instead.
                let rung = crate::climbing::RUNG_SPACING;
                let on_rungs = (traversal == mmorpg_core::TraversalView::ClimbingLadder)
                    .then(|| crate::climbing::rung_offset(&self.rungs, feet))
                    .flatten();
                let target = match on_rungs {
                    Some(offset) if vertical.abs() < imported::CLIMB_MOVING_SPEED => {
                        (imported::LADDER_IDLE_RUNG_OFFSET - offset + rung / 2.).rem_euclid(rung)
                            - rung / 2.
                    }
                    _ => 0.,
                };
                let rung_lift = self.rung_lifts.entry(entity).or_default();
                *rung_lift += (target - *rung_lift)
                    * if reduced {
                        1.
                    } else {
                        1. - (-input.dt / 0.12).exp()
                    };
                let rung_lift = *rung_lift;
                let (posture, face, bed) = self.social_cues(snapshot, unit, entity, yaw);
                let durations = &self.durations;
                let mut animation = self.playbacks.entry(entity).or_default().advance(
                    kind.clips(),
                    |clip| {
                        durations
                            .get(&(kind, clip.to_owned()))
                            .copied()
                            .unwrap_or(0.)
                    },
                    imported::Cues {
                        traversal,
                        motions,
                        rungs: on_rungs.map(|offset| (offset + rung_lift).rem_euclid(rung)),
                        speed,
                        direction: (-loc.right).atan2(loc.forward),
                        turn: loc.turn,
                        vertical_speed: vertical,
                        // The zone says when a player is off the ground (#1527); for the
                        // viewer in hosted play, the prediction does.
                        airborne: (unit.record.kind == EntityKind::Player)
                            .then_some(unit.record.flags.airborne),
                        water,
                        dead,
                        guard,
                        stunned,
                        rooted,
                        rolling,
                        engaged: if unit.record.kind == EntityKind::Player {
                            unit.record.flags.weapon_drawn
                        } else {
                            unit.record.flags.in_combat
                        },
                        weapon_drawn: (unit.record.kind == EntityKind::Player)
                            .then_some(unit.record.flags.weapon_drawn),
                        posture,
                        talking: Some(entity) == self.interaction.npc.map(EntityRef::Npc),
                        face,
                        loadout,
                        // What a resident holds on its routine (#904), by the zone's clock, and
                        // a signaler's horn through its call (#952), and a hunter's spear, catch
                        // or stick on its outing (#991).
                        chore: match entity {
                            EntityRef::Npc(npc) => {
                                let chores = chores::Chores::get();
                                chores
                                    .hunting(unit.record.flags.posture)
                                    .unwrap_or_else(|| {
                                        chores.resident(
                                            &self.content,
                                            npc,
                                            snapshot.tick,
                                            unit.record.velocity != [0; 3],
                                        )
                                    })
                            }
                            // A player's carried load (#1077) in both arms.
                            EntityRef::Player(_) => unit
                                .record
                                .flags
                                .load
                                .and_then(|load| chores::Chores::get().load(load)),
                            _ => self
                                .horns
                                .get(&entity)
                                .filter(|horn| horn.held(seconds))
                                .map(|_| signal::HORN),
                        },
                        // The Redbrand Bandit flanks and falls back on its sword footwork (#963).
                        footwork: resident == Some(Resident::RedbrandBandit)
                            && unit.record.flags.in_combat,
                        shield_guard: snapshot.viewer.fight.is_none()
                            && shield_guards(resident, &unit.record)
                            && !stunned,
                        // A player's loops keep the zone's phase (#1645), each resident, beast or
                        // raised skeleton keeps its own gait clock (#1692, #1724).
                        tick: match entity {
                            _ if unit.record.kind == EntityKind::Player => {
                                self.tick_clock.at(seconds)
                            }
                            _ if beast || matches!(entity, EntityRef::Npc(_)) => {
                                #[allow(clippy::cast_precision_loss)]
                                let offset = mmorpg_core::hurt::gait_clock(0, entity.id()) as f64;
                                self.tick_clock.at(seconds).map(|tick| tick + offset)
                            }
                            _ => None,
                        },
                        pace: match entity {
                            _ if unit.record.kind == EntityKind::Player => {
                                imported::GaitPace::Player
                            }
                            _ if beast => imported::GaitPace::of_phased(kind.body_plan()),
                            _ => imported::GaitPace::Travel,
                        },
                        now: seconds,
                        dt: input.dt,
                        reduced,
                    },
                    self.blend,
                );
                // A mantle's in-place clip holds the drawn body on its authored root path,
                // trailing the projected body within a bound (#500).
                let lift = self.aligns.entry(entity).or_default().advance(
                    motions,
                    animation.lower,
                    feet,
                    yaw,
                    input.dt,
                    reduced,
                );
                // A strike's planted feet hold the drawn body still (#900), within a bound.
                let footing = self.foot_locks.entry(entity).or_default().advance(
                    motions,
                    animation.lower,
                    feet,
                    input.dt,
                    reduced,
                );
                // A bed clip eases the drawn body onto the mattress (#619); the zone's position
                // stays beside the bed.
                let rest = self.rests.entry(entity).or_default();
                let in_bed = kind
                    .clips()
                    .social
                    .is_some_and(|s| s.on_furniture(animation.lower.0));
                *rest += (f64::from(u8::from(in_bed)) - *rest)
                    * if reduced {
                        1.
                    } else {
                        1. - (-input.dt / 0.12).exp()
                    };
                let drawn_bed = bed.map_or([0.; 3], |bed| [bed[0] * *rest, 0., bed[1] * *rest]);
                let root = Frame {
                    p: std::array::from_fn(|axis| {
                        feet[axis]
                            + lift[axis]
                            + footing[axis]
                            + recoil[axis]
                            + drawn_bed[axis]
                            + if axis == 1 { rung_lift } else { 0. }
                    }),
                    ..root
                };
                let fight = match entity {
                    EntityRef::Player(id) if !shifted => snapshot
                        .fight_poses
                        .iter()
                        .find(|p| p.player == id)
                        .cloned()
                        .map(fight_rig::CombatPose::Player),
                    EntityRef::Creature(_) if kind == Kind::Ranger => {
                        foe.cloned().map(fight_rig::CombatPose::Foe)
                    }
                    _ => None,
                };
                let mut combat_height = None;
                if let Some(foe) = foe {
                    if kind == Kind::Wolf
                        && let Some(pose) = foe.wolf_clip()
                    {
                        animation.layers.clear();
                        animation.layers.push(imported::Layer {
                            clip: pose.clip,
                            time: pose.seconds,
                            weight: 1.,
                            mask: imported::Mask::All,
                        });
                        combat_height = Some(f64::from(mmorpg_core::sim_fight::wolf::HEIGHT));
                    } else if kind == Kind::Ranger {
                        combat_height = foe.kind().map(|kind| f64::from(kind.height()));
                    }
                }
                let mut imported = ImportedUnit {
                    fight,
                    entity,
                    id: id.clone(),
                    kind,
                    root: swim::lean(root, animation.attitude, f64::from(half[1]) * 2.),
                    // The shifted Druid is drawn at the wolf form's one height (#1692), the
                    // height it is struck and collides at, on its own feet.
                    height: if let Some(height) = combat_height {
                        height
                    } else if shifted {
                        f64::from(position_f32(mmorpg_core::WOLF_FORM_HALF_EXTENTS_UNITS)[1]) * 2.
                    } else {
                        f64::from(half[1]) * 2.
                    },
                    animation,
                    // A companion wolf is tinted; a raised skeleton (#1704) is drawn as authored.
                    tint: imported_tint(
                        dead,
                        entity.kind() == EntityKind::Minion && kind == Kind::Wolf,
                    ),
                    loadout,
                    variety: resident.filter(|r| r.varied()).map(|_| entity.id()),
                    resident,
                    outfit: match entity {
                        EntityRef::Player(_) if !shifted => class.map(|c| {
                            Outfit::new(c.class, self.equipment.as_ref().filter(|_| viewer))
                        }),
                        _ => None,
                    },
                    look: match entity {
                        EntityRef::Player(id) if !shifted && kind == Kind::Ranger => {
                            let body = if viewer {
                                input.viewer.choice.or(class)
                            } else {
                                class
                            };
                            body.map(|body| {
                                let projected = snapshot
                                    .looks
                                    .binary_search_by_key(&id, |look| look.player)
                                    .ok()
                                    .map(|at| &snapshot.looks[at].look);
                                let edited = input.viewer.look.as_ref().filter(|_| viewer);
                                appearance::PlayerLook::resolve(body.sex, edited.or(projected))
                            })
                        }
                        // A resident wears its own look on the generic body (#1646).
                        _ => resident.map(|resident| {
                            resident_look::resident_look(resident, Some(entity.id()))
                        }),
                    },
                    headwear: (viewer && !dead && !shifted).then_some(input.viewer.headwear),
                    swing: sway::Swing::default(),
                    bow: None,
                    aim: self.aims.get(&entity).map_or(0., |aim| aim.at(seconds)),
                    level: 0,
                };
                // A monster's level of detail (#1704) by its distance from the viewer's body,
                // which the camera follows.
                if let (Some(lods), Some(eye)) = (kind.lods(), eye) {
                    let distance = (f64::from(eye[0]) - feet[0])
                        .hypot(f64::from(eye[2]) - feet[2])
                        .hypot(f64::from(eye[1]) - feet[1] - imported.height / 2.);
                    imported.level = lods.level(imported.height, distance, self.lod_bias);
                }
                // A dead bat (#995) lies on the ground under its hovering pose's floor.
                if dead {
                    imported.root.p[1] -= kind.corpse_drop();
                }
                if imported.loadout == Some(Loadout::BowAndQuiver) {
                    imported.bow = kind.bow_shot(&imported.animation);
                }
                let dress = (
                    kind,
                    imported.loadout,
                    imported.resident,
                    imported.variety,
                    imported.outfit,
                );
                let (worn, spring) = self
                    .sways
                    .entry(entity)
                    .or_insert_with(|| (dress, sway::Sway::default()));
                sway::wear(worn, spring, dress);
                let distance = eye.map_or(0., |eye| {
                    f64::from(eye[0] - unit.centre[0]).hypot(f64::from(eye[2] - unit.centre[2]))
                });
                imported.swing = spring.advance(sway::Motion {
                    feet,
                    yaw,
                    distance,
                    dt: input.dt,
                    reduced,
                    actions: self.playbacks[&entity].actions_begun(),
                });
                out.imported.push(imported);
            } else if awaited {
                // Its art is on its way (#1470): nothing stands in for it.
            } else {
                let life = self.life(entity, dead, input.dt, reduced);
                // The viewer plays its own projected cast; every other actor its observed attempts.
                let action = if dead || reduced {
                    None
                } else if viewer {
                    action
                } else {
                    self.effects.action_for(entity, seconds)
                };
                let body = self.procedural(entity, unit, &id, root, half, loc, action, life);
                out.draws.extend(body);
            }
            let body = start..out.draws.len();
            if !dead
                && !reduced
                && !awaited
                && let Some(trail) = sweep
                    .and_then(|swing| swing.trail(&id, feet, mmorpg_core::DIRECTED_PITCH, seconds))
            {
                out.draws.push(trail);
            }
            if let Some(mmorpg_core::FoeMotion::Humanoid {
                ring: Some((centre, radius, fill)),
                ..
            }) = foe.map(|pose| &pose.motion)
            {
                let radius = metres(i32::from(*radius));
                for (layer, r, opacity) in [
                    ("area", radius, 0.22),
                    ("windup", radius * f64::from(*fill) / 65535., 0.48),
                ] {
                    if r <= 0. {
                        continue;
                    }
                    let mut p = centre.map(metres);
                    p[1] += if layer == "area" { 0.025 } else { 0.035 };
                    let mut warning = self.resources.primitive(
                        format!("{id}-smash-{layer}"),
                        Primitive::Post(r, 0.015),
                        0xef4825,
                        Frame { p, q: IQ },
                    );
                    warning.material.opacity = opacity;
                    warning.material.unlit = true;
                    out.draws.push(warning);
                }
            }
            // Health shows in each client's screen-space nameplate (#1651), not as world boxes.
            if entity.kind() != EntityKind::Player && snapshot.viewer.target == Some(entity) {
                let mut ring = self.resources.primitive(
                    format!("{id}-target-ring"),
                    Primitive::Post(f64::from(half[0].max(half[2])) + 0.35, 0.04),
                    0xf2d15f,
                    Frame {
                        p: [feet[0], feet[1] + 0.02, feet[2]],
                        q: IQ,
                    },
                );
                ring.material.opacity = 0.85;
                ring.material.unlit = true;
                out.draws.push(ring);
                // A selected powder barrel shows its blast's reach (#954).
                let powder = entity.kind() == EntityKind::Creature
                    && self
                        .content
                        .creature_template(CreatureTemplateId::new(unit.record.appearance))
                        .and_then(CreatureTemplate::prop)
                        == Some(PropKind::ExplosiveBarrel);
                if powder {
                    out.draws
                        .extend(breakables::blast_ring(&mut self.resources, &id, feet));
                }
            }
            if let Some(cue) = self
                .interaction_cue
                .filter(|cue| cue.anchor == mmorpg_client_model::interaction::Anchor::Unit(entity))
            {
                out.draws.push(interaction_cue::ring(
                    &mut self.resources,
                    cue,
                    feet,
                    f64::from(half[0].max(half[2])) + interaction_cue::UNIT_MARGIN,
                ));
            }
            if self.bodies {
                self.body_shapes(&mut out.draws, &id, entity, unit.centre, half);
            }
            out.units.push(UnitView {
                entity,
                id,
                feet,
                centre_y: unit.centre[1],
                yaw,
                label: [unit.centre[0], bar_y + 0.15, unit.centre[2]],
                body,
            });
        }
        self.spot_cue(&mut out.draws);
        if !reduced {
            let kit = self.kit_effects.drawn().then_some(&mut out.effects);
            out.draws.extend(
                self.effects
                    .nodes(&mut self.resources, seconds, &anchors, kit),
            );
        }
        if self.kit_effects.drawn() {
            out.effects
                .extend(self.kit_effects.frame(seconds, &anchors, reduced));
        }
        self.projectiles(&mut out.draws, &mut out.effects, snapshot, seconds);
        self.training_guides
            .append(snapshot, &self.content, &mut out.draws);
        self.platforms(&mut out, snapshot);
        let viewer = input
            .units
            .iter()
            .find(|unit| unit.record.entity() == EntityRef::Player(self.player_id))
            .map(|unit| {
                let half = self.half(unit.record.entity(), &unit.record);
                [
                    f64::from(unit.centre[0]),
                    f64::from(unit.centre[1] - half[1]),
                    f64::from(unit.centre[2]),
                ]
            });
        self.traps(&mut out.draws, snapshot, viewer);
        out.draws.extend(
            self.structures
                .frame(&snapshot.pieces, seconds, viewer, reduced),
        );
        let summoned: Vec<_> = snapshot
            .summoned
            .iter()
            .map(|view| (*view, self.rendered(view.centre)))
            .collect();
        out.draws
            .extend(self.summoned.frame(&summoned, seconds, reduced));
        for view in &snapshot.debris {
            let centre = self.rendered(view.position);
            out.draws
                .extend(breakables::piece(&mut self.resources, view, centre));
        }
        // Loads set down on the ground (#1077).
        for (index, load) in snapshot.loads.iter().enumerate() {
            let base = self.rendered(load.at);
            out.draws
                .extend(loads::set_down(&mut self.resources, index, load, base));
        }
        // A merchant on its cart journey (#992) pushes its handcart.
        for unit in input.units {
            if unit.record.kind != mmorpg_core::EntityKind::Npc
                || unit.record.flags.posture != mmorpg_core::PostureView::Hauling
            {
                continue;
            }
            let entity = unit.record.entity();
            let half = self.half(entity, &unit.record);
            let feet = [
                f64::from(unit.centre[0]),
                f64::from(unit.centre[1] - half[1]),
                f64::from(unit.centre[2]),
            ];
            let yaw = f64::from(unit.yaw);
            // The wheels roll with the ground covered along the heading.
            let travelled = feet[0] * yaw.sin() + feet[2] * yaw.cos();
            let id = format!("npc-{}", unit.record.id);
            out.draws.extend(cart::handcart(
                &mut self.resources,
                &id,
                feet,
                yaw,
                travelled,
            ));
        }
        self.combat_marks.draw(
            &mut self.resources,
            |target| {
                let anchor = anchors.get(&target)?;
                let recoil = self
                    .recoils
                    .get(&target)
                    .filter(|_| !reduced)
                    .map_or([0.; 3], |hit| hit.recoil(seconds));
                Some(Frame {
                    p: [
                        anchor.feet[0] + recoil[0],
                        anchor.centre + recoil[1],
                        anchor.feet[2] + recoil[2],
                    ],
                    q: qa(1, anchor.yaw),
                })
            },
            eye,
            seconds,
            reduced,
            &mut out.draws,
        );
        self.resources.retire_unused();
        out.kick = self.settle_kick(seconds, reduced);
        out
    }

    /// Where each unit stands this frame, placed as [`Self::frame`] places it, and the viewer's
    /// camera kick, without drawing anything: no draws, imported models, platforms or effects.
    /// For a client whose units another presentation draws (the browser page while the native
    /// presentation draws its world on WebGPU, #1450), which still needs where units stand for
    /// its camera and interface. The pushed projections' sounds and impacts are unaffected.
    pub fn stand(&mut self, input: &FrameInput<'_>) -> UnitFrame {
        self.forget_absent(input);
        let mut out = UnitFrame::default();
        for unit in input.units {
            let entity = unit.record.entity();
            if crate::livestock::is_livestock(&self.content, entity) {
                continue;
            }
            let Stance {
                feet, yaw, bar_y, ..
            } = self.stance(input, unit);
            out.units.push(UnitView {
                entity,
                id: unit_id(entity, unit.record.id),
                feet,
                centre_y: unit.centre[1],
                yaw,
                label: [unit.centre[0], bar_y + 0.15, unit.centre[2]],
                body: 0..0,
            });
        }
        out.kick = self.settle_kick(input.seconds, input.reduced_motion);
        out
    }

    /// The units to draw this frame (#1704): `input`'s, and the summoned skeletons the zone has
    /// just let crumble. The zone removes a minion the moment it crumbles, so a skeleton that
    /// vanishes within [`CRUMBLE_SEEN_METRES`] of the viewer (well inside the zone's interest,
    /// so it did not merely leave it) is drawn dead where it stood through its `Death`. A
    /// skeleton first seen after the first frame was just raised and plays its `Raise`.
    fn raise_and_crumble<'a>(
        &mut self,
        input: &FrameInput<'a>,
    ) -> std::borrow::Cow<'a, [SampledUnit]> {
        let seconds = input.seconds;
        let eye = input
            .units
            .iter()
            .find(|unit| unit.record.entity() == EntityRef::Player(self.player_id))
            .map(|unit| unit.centre);
        let raised = Kind::Skeleton
            .raise()
            .and_then(|raise| self.clip(Kind::Skeleton, raise));
        let death = self.duration(Kind::Skeleton, Kind::Skeleton.clips().death);
        let before = std::mem::take(&mut self.skeletons);
        for unit in input.units {
            let entity = unit.record.entity();
            if !matches!(entity, EntityRef::Minion(_))
                || Kind::of(entity, &unit.record, &self.content) != Some(Kind::Skeleton)
            {
                continue;
            }
            if self.framed
                && !before.contains_key(&entity)
                && let Some((raise, length)) = raised
            {
                self.playbacks.entry(entity).or_default().strike(
                    raise,
                    length,
                    Region::Whole,
                    seconds,
                );
            }
            self.skeletons.insert(entity, unit.clone());
        }
        for (entity, last) in before {
            if self.skeletons.contains_key(&entity) || death <= 0. {
                continue;
            }
            let near = eye.is_some_and(|eye| {
                f64::from(eye[0] - last.centre[0]).hypot(f64::from(eye[2] - last.centre[2]))
                    <= CRUMBLE_SEEN_METRES
            });
            if near {
                let mut dead = last;
                dead.record.flags.dead = true;
                dead.record.velocity = [0; 3];
                self.crumbling.insert(
                    entity,
                    (dead, seconds + f64::from(death) + CRUMBLE_HOLD_SECONDS),
                );
            }
        }
        self.crumbling
            .retain(|entity, (_, until)| !self.skeletons.contains_key(entity) && seconds < *until);
        self.framed = true;
        if self.crumbling.is_empty() {
            return std::borrow::Cow::Borrowed(input.units);
        }
        input
            .units
            .iter()
            .cloned()
            .chain(self.crumbling.values().map(|(unit, _)| unit.clone()))
            .collect()
    }

    /// Forgets the per-unit state of units `input` no longer shows, and what has run out.
    fn forget_absent(&mut self, input: &FrameInput<'_>) {
        let seconds = input.seconds;
        let present: BTreeSet<_> = input.units.iter().map(|u| u.record.entity()).collect();
        self.animators.retain(|e, _| present.contains(e));
        self.playbacks.retain(|e, _| present.contains(e));
        self.aims
            .retain(|e, aim| present.contains(e) && !aim.done(seconds));
        self.timed_swings
            .retain(|e, swing| present.contains(e) && seconds <= swing.until());
        // A unit back from an interest gap swings again from rest.
        self.sways.retain(|e, _| present.contains(e));
        self.aligns.retain(|e, _| present.contains(e));
        self.foot_locks.retain(|e, _| present.contains(e));
        self.recoils
            .retain(|e, impact| present.contains(e) && impact.live(seconds));
        self.rung_lifts.retain(|e, _| present.contains(e));
        self.deaths.retain(|e, _| present.contains(e));
        self.stuns
            .retain(|e, &mut until| present.contains(e) && input.seconds < until);
        self.hastes
            .retain(|e, &mut until| present.contains(e) && input.seconds < until);
        // An unanswered wind-up lets go after its bound; a dead viewer prepares nothing.
        self.preparation = self.preparation.filter(|preparation| {
            !input.snapshot.viewer.dead && preparation.answer_by.is_none_or(|by| seconds < by)
        });
    }

    /// Where `unit` stands and faces this frame.
    fn stance(&self, input: &FrameInput<'_>, unit: &SampledUnit) -> Stance {
        let entity = unit.record.entity();
        let half = self.half(entity, &unit.record);
        let feet = [
            f64::from(unit.centre[0]),
            f64::from(unit.centre[1] - half[1]),
            f64::from(unit.centre[2]),
        ];
        let viewer = entity == EntityRef::Player(self.player_id);
        let yaw = f64::from(
            input
                .viewer
                .preview_yaw
                .filter(|_| viewer)
                .unwrap_or(unit.yaw),
        );
        // The zone fixes a swing's facing when it begins; turning afterwards never
        // rotates its blade or trail. Movement still uses the sampled body position.
        let sweep = self
            .timed_swings
            .get(&entity)
            .copied()
            .filter(|_| !unit.record.flags.dead);
        let yaw = sweep
            .filter(|swing| input.seconds <= swing.began + swing.startup + swing.active)
            .map_or(yaw, |swing| swing.yaw());
        Stance {
            half,
            feet,
            viewer,
            sweep,
            yaw,
            bar_y: unit.centre[1] + half[1] + 0.3,
        }
    }

    /// The viewer's camera kick (#900), which settles after its blow; zero under reduced motion.
    fn settle_kick(&mut self, seconds: f64, reduced: bool) -> [f32; 3] {
        self.kick = self.kick.filter(|impact| impact.live(seconds));
        #[allow(clippy::cast_possible_truncation)]
        self.kick.filter(|_| !reduced).map_or([0.; 3], |impact| {
            impact.kick(seconds).map(|axis| axis as f32)
        })
    }

    /// The body overlay's shapes for one unit around its body `centre` (metres): the upright
    /// capsule `mmorpg-core` moves players, creatures and minions as (radius the wider horizontal
    /// half extent, `physics::rapier::capsule`), or the fixed box a resident stands as.
    fn body_shapes(
        &mut self,
        draws: &mut Vec<Draw>,
        id: &str,
        entity: EntityRef,
        centre: [f32; 3],
        half: [f32; 3],
    ) {
        let [x, y, z] = centre.map(f64::from);
        let at = |dy: f64| Frame {
            p: [x, y + dy, z],
            q: IQ,
        };
        let shapes = if entity.kind() == EntityKind::Npc {
            vec![(
                "box",
                Primitive::Box(half.map(|h| f64::from(h) * 2.)),
                at(0.),
            )]
        } else {
            let radius = f64::from(half[0].max(half[2]));
            let straight = (f64::from(half[1]) - radius).max(0.);
            vec![
                ("shaft", Primitive::Post(radius, straight * 2.), at(0.)),
                ("top", Primitive::Ball(radius), at(straight)),
                ("bottom", Primitive::Ball(radius), at(-straight)),
            ]
        };
        for (part, shape, frame) in shapes {
            let mut draw =
                self.resources
                    .primitive(format!("{id}-body-{part}"), shape, 0x3f_d0ff, frame);
            draw.material.opacity = 0.3;
            draw.material.unlit = true;
            draw.material.double_sided = true;
            draws.push(draw);
        }
    }

    /// Moving platforms (#56) where their schedule puts them at the projection's tick: a
    /// stone pillar with a plank top, or where a client's kit piece stands instead. Content
    /// and tick decide; nothing is simulated here.
    fn platforms(&mut self, out: &mut UnitFrame, snapshot: &ZoneSnapshot) {
        for platform in self.content.platforms() {
            let rendered = self.rendered(platform.centre_at(snapshot.tick));
            let [x, y, z] = position_f32(platform.half_extents).map(f64::from);
            if self.kit_platforms.contains(&platform.id) {
                out.platforms.push(PlatformView {
                    platform: platform.id,
                    base: [rendered[0], rendered[1] - y as f32, rendered[2]],
                });
                continue;
            }
            let centre = rendered.map(f64::from);
            let id = format!("platform-{}", platform.id.get());
            let draws = &mut out.draws;
            draws.push(self.resources.primitive(
                format!("{id}-pillar"),
                Primitive::Box([2. * x, 2. * y - 0.06, 2. * z]),
                0x8c8478,
                Frame {
                    p: [centre[0], centre[1] - 0.03, centre[2]],
                    q: IQ,
                },
            ));
            draws.push(self.resources.primitive(
                format!("{id}-top"),
                Primitive::Box([2. * x, 0.06, 2. * z]),
                0x7a5a3a,
                Frame {
                    p: [centre[0], centre[1] + y - 0.03, centre[2]],
                    q: IQ,
                },
            ));
        }
    }

    /// Arrows and bolts where the zone says they are (#286): a shaft behind the tip along its
    /// heading and pitch, and a dark head, or the `spell-effects` meshes while the client draws
    /// them (#894). A magic missile (#289) is a fiery ball with a
    /// short trail; a shadow missile (#301) is a violet one with a green core. A Rogue's
    /// throwing knife (#290) is a short dark grip behind a steel blade.
    fn projectiles(
        &mut self,
        draws: &mut Vec<Draw>,
        effects: &mut Vec<kit_effects::Instance>,
        snapshot: &ZoneSnapshot,
        seconds: f64,
    ) {
        self.bursts.retain(|id, _| {
            snapshot
                .projectiles
                .iter()
                .any(|projectile| projectile.burst && projectile.id == *id)
        });
        for projectile in &snapshot.projectiles {
            let (length, width, shaft, head) = match projectile.kind {
                ProjectileKind::Flask | ProjectileKind::Bomb | ProjectileKind::Smoke => {
                    self.thrown(draws, projectile, snapshot.tick);
                    continue;
                }
                ProjectileKind::Knife => (0.22, 0.025, 0x2a2420, 0xc4c9cc),
                ProjectileKind::Arrow => (0.8, 0.03, 0xb08a5b, 0x4a4d52),
                ProjectileKind::Bolt => (0.45, 0.045, 0x5c3f28, 0x3a3c40),
                ProjectileKind::Missile => (0.5, 0.08, 0xff8a2a, 0xffd36a),
                ProjectileKind::Shadow => (0.5, 0.08, 0x5a2a8a, 0x9cff7a),
                // A Cleric's holy missile (#303): gold with a white core.
                ProjectileKind::Holy => (0.5, 0.08, 0xffc94a, 0xfff6d8),
                // A Druid's nature missile (#304): leaf green with a pale core.
                ProjectileKind::Nature => (0.5, 0.08, 0x5fbf3a, 0xd8ffb0),
            };
            let turn = |value: f64| value / 65_536. * std::f64::consts::TAU;
            let tip = Frame {
                p: self.rendered(projectile.position).map(f64::from),
                q: qm(
                    qa(1, turn(f64::from(projectile.yaw))),
                    qa(0, -turn(f64::from(projectile.pitch))),
                ),
            };
            // The bundles' arrows, bolts, knives and school missiles fly instead (#894).
            if self.kit_effects.drawn()
                && let Some(shot) =
                    kit_effects::KitEffects::shot(projectile.id, projectile.kind, tip, seconds)
            {
                effects.push(shot);
                continue;
            }
            let id = format!("projectile-{}", projectile.id);
            if projectile.kind.is_magic() {
                draws.push(self.resources.primitive(
                    format!("{id}-ball"),
                    Primitive::Ball(0.12),
                    head,
                    tip,
                ));
                draws.push(self.resources.primitive(
                    format!("{id}-trail"),
                    Primitive::Box([width, width, length]),
                    shaft,
                    offset(tip, [0., 0., -length / 2.]),
                ));
                continue;
            }
            draws.push(self.resources.primitive(
                format!("{id}-shaft"),
                Primitive::Box([width, width, length]),
                shaft,
                offset(tip, [0., 0., -length / 2.]),
            ));
            draws.push(self.resources.primitive(
                format!("{id}-head"),
                Primitive::Box([width * 2.5, width * 2.5, 0.08]),
                head,
                offset(tip, [0., 0., -0.04]),
            ));
        }
    }

    /// A Rogue's thrown flask or bomb (#290): a green glass flask with a cork, or a black bomb
    /// with a glowing fuse, resting on its lowest point. Bursting, it is a glowing ball that
    /// swells to the zone's splash (3 m) or blast (4 m) radius and fades.
    fn thrown(
        &mut self,
        draws: &mut Vec<Draw>,
        projectile: &mmorpg_core::ProjectileView,
        tick: u64,
    ) {
        let [x, y, z] = self.rendered(projectile.position).map(f64::from);
        let id = format!("projectile-{}", projectile.id);
        if projectile.kind == ProjectileKind::Smoke {
            self.smoke(draws, projectile, tick, [x, y, z], &id);
            return;
        }
        let bomb = projectile.kind == ProjectileKind::Bomb;
        if projectile.burst {
            let first = *self.bursts.entry(projectile.id).or_insert(tick);
            #[allow(clippy::cast_precision_loss)]
            let t = (tick.saturating_sub(first) as f64 / f64::from(mmorpg_core::BURST_TICKS))
                .clamp(0., 1.);
            let (radius, color, glow) = if bomb {
                (4., 0xffa23a, [1.0, 0.55, 0.15])
            } else {
                (3., 0x8fe05a, [0.45, 0.9, 0.25])
            };
            // Six sizes keep the shared mesh cache small.
            let step = (t * 6.).ceil() / 6.;
            let mut flash = self.resources.primitive(
                format!("{id}-burst"),
                Primitive::Ball(radius * (0.3 + 0.7 * step)),
                color,
                Frame {
                    p: [x, y, z],
                    q: IQ,
                },
            );
            flash.material.emissive = glow;
            flash.material.unlit = true;
            #[allow(clippy::cast_possible_truncation)]
            let fade = (1. - t) as f32;
            flash.material.opacity = 0.15 + 0.6 * fade;
            draws.push(flash);
            return;
        }
        let (radius, body) = if bomb {
            (0.13, 0x2b2b2e)
        } else {
            (0.09, 0x5fbf3a)
        };
        let centre = [x, y + radius, z];
        let mut shell = self.resources.primitive(
            format!("{id}-body"),
            Primitive::Ball(radius),
            body,
            Frame { p: centre, q: IQ },
        );
        if !bomb {
            shell.material.opacity = 0.85;
        }
        draws.push(shell);
        if bomb {
            let mut spark = self.resources.primitive(
                format!("{id}-spark"),
                Primitive::Ball(0.04),
                0xffc04a,
                Frame {
                    p: [x, y + 2. * radius + 0.03, z],
                    q: IQ,
                },
            );
            spark.material.emissive = [1.0, 0.7, 0.2];
            spark.material.unlit = true;
            draws.push(spark);
        } else {
            draws.push(self.resources.primitive(
                format!("{id}-cork"),
                Primitive::Box([0.05, 0.06, 0.05]),
                0x8a6a4a,
                Frame {
                    p: [x, y + 2. * radius + 0.02, z],
                    q: IQ,
                },
            ));
        }
    }

    /// A Rogue's smoke bomb (#949): a small grey bomb with a pale cap in flight, and once it
    /// bursts a billowing grey cloud of the zone's 3 m that swells at once, stands for as long as
    /// the zone keeps its burst (the cloud's 4 s) and thins out over its last second.
    fn smoke(
        &mut self,
        draws: &mut Vec<Draw>,
        projectile: &mmorpg_core::ProjectileView,
        tick: u64,
        [x, y, z]: [f64; 3],
        id: &str,
    ) {
        if !projectile.burst {
            let radius = 0.1;
            draws.push(self.resources.primitive(
                format!("{id}-body"),
                Primitive::Ball(radius),
                0x55585c,
                Frame {
                    p: [x, y + radius, z],
                    q: IQ,
                },
            ));
            draws.push(self.resources.primitive(
                format!("{id}-cap"),
                Primitive::Box([0.06, 0.04, 0.06]),
                0xd8d4c8,
                Frame {
                    p: [x, y + 2. * radius + 0.01, z],
                    q: IQ,
                },
            ));
            return;
        }
        let first = *self.bursts.entry(projectile.id).or_insert(tick);
        let age = tick.saturating_sub(first);
        let lasts = u64::from(mmorpg_core::ability::smoke_bomb_ticks());
        let swell_ticks = u64::from(mmorpg_core::BURST_TICKS);
        #[allow(clippy::cast_precision_loss)]
        let swell = (age as f64 / swell_ticks as f64).clamp(0., 1.);
        // Four sizes keep the shared mesh cache small.
        let swell = (swell * 4.).ceil().max(1.) / 4.;
        let fade_ticks = lasts.min(60);
        #[allow(clippy::cast_precision_loss)]
        let thin = (lasts.saturating_sub(age) as f64 / fade_ticks as f64).clamp(0., 1.);
        // A tall middle puff and six around it, the outer ones reaching the cloud's 3 m.
        let puffs: [([f64; 3], f64); 7] = [
            ([0., 1.1, 0.], 1.8),
            ([1.6, 0.8, 0.], 1.4),
            ([-1.6, 0.8, 0.], 1.4),
            ([0.8, 0.75, 1.4], 1.35),
            ([-0.8, 0.75, 1.4], 1.35),
            ([0.8, 0.75, -1.4], 1.35),
            ([-0.8, 0.75, -1.4], 1.35),
        ];
        for (index, ([dx, dy, dz], radius)) in puffs.into_iter().enumerate() {
            let mut puff = self.resources.primitive(
                format!("{id}-smoke-{index}"),
                Primitive::Ball(radius * swell),
                if index == 0 { 0xc4c2bd } else { 0xa9a7a2 },
                Frame {
                    p: [x + dx * swell, y - 0.15 + dy * swell, z + dz * swell],
                    q: IQ,
                },
            );
            // Unlit, so the puffs show no specular rim and overlap into a soft, denser middle.
            puff.material.unlit = true;
            #[allow(clippy::cast_possible_truncation)]
            let opacity = (0.05 + 0.4 * thin) as f32;
            puff.material.opacity = opacity;
            draws.push(puff);
        }
    }

    /// Alive, or dead with its fall progress: only a witnessed life-to-death transition falls;
    /// a corpse first seen dead, or reduced motion, lies settled.
    fn life(&mut self, entity: EntityRef, dead: bool, dt: f64, reduced: bool) -> animation::Life {
        let previous = self.deaths.get(&entity).copied();
        if !dead {
            self.deaths.insert(entity, None);
            return animation::Life::Alive;
        }
        let progress = match previous {
            Some(None) if !reduced => 0.,
            Some(Some(progress)) if !reduced => (progress + dt.max(0.) / 0.45).min(1.),
            _ => 1.,
        };
        self.deaths.insert(entity, Some(progress));
        animation::Life::Dead { progress }
    }

    fn imported_kind(&self, entity: EntityRef, record: &EntitySnapshot) -> Option<Kind> {
        self.art(entity, record)
            .filter(|&model| self.drawable(entity, model))
            .map(|(kind, _)| kind)
    }

    fn resident(&self, entity: EntityRef, record: &EntitySnapshot) -> Option<Resident> {
        if self.residents {
            self.art(entity, record)?.1
        } else {
            None
        }
    }

    fn procedural(
        &mut self,
        entity: EntityRef,
        unit: &SampledUnit,
        id: &str,
        root: Frame,
        half: [f32; 3],
        loc: animation::Locomotion,
        action: Option<animation::Action>,
        life: animation::Life,
    ) -> Vec<Draw> {
        let dead = life.dead();
        let template = (entity.kind() == EntityKind::Creature)
            .then(|| {
                self.content
                    .creature_template(CreatureTemplateId::new(unit.record.appearance))
            })
            .flatten();
        if let Some((kind, t)) = template.and_then(|t| Some((t.prop()?, t))) {
            if kind == PropKind::TrainingDummy {
                return breakables::training_target(&mut self.resources, id, root, t);
            }
            return breakables::standing(
                &mut self.resources,
                id,
                root,
                kind,
                f64::from(t.half_extents[1]) / f64::from(UNITS_PER_METRE),
            );
        }
        // Minions, Mirefins and ogres have imported models (#1704) and are never drawn here.
        let family = template.map(|t| t.family);
        let accent = family.map_or(0x4f9d5d, |f| creatures::accent(&unit.record, f));
        let half = half.map(f64::from);
        if family.is_some()
            || matches!(entity, EntityRef::Npc(id) if self.content.npc(id).is_some())
        {
            return creatures::humanoid(
                &mut self.resources,
                id,
                root,
                half,
                loc,
                // NPCs keep their idle; only creatures act.
                action.filter(|_| entity.kind() == EntityKind::Creature),
                life,
            );
        }
        let c = if dead { shade(accent, 0.45) } else { accent };
        let mut body = vec![self.resources.primitive(
            format!("{id}-body"),
            Primitive::Box(if dead {
                [half[0] * 2., 0.16, half[1] * 2.]
            } else {
                half.map(|v| v * 2.)
            }),
            c,
            offset(root, [0., if dead { 0.08 } else { half[1] }, 0.]),
        )];
        if !dead {
            body.push(self.resources.primitive(
                format!("{id}-nose"),
                Primitive::Box([0.12, 0.12, 0.12]),
                0xead9b5,
                offset(root, [0., half[1] * 1.4, half[2] + 0.06]),
            ));
        }
        body
    }
}

/// Which of a humanoid's three death falls (`Death_Back`, `Death_Fwd`, `Death_Spin`) a killing
/// blow by `source` with `cut` fells `victim` with (#1802): a flat cut spins it round, any other
/// blow throws it away from its striker, back when struck from its front, forward from behind.
/// `None` when either is not projected.
fn death_fall(
    snapshot: &ZoneSnapshot,
    victim: EntityRef,
    source: EntityRef,
    cut: Option<mmorpg_core::Cut>,
) -> Option<u8> {
    if cut
        .and_then(mmorpg_core::Cut::across)
        .is_some_and(|[left, _]| left.abs() >= 800)
    {
        return Some(2);
    }
    let record = |entity: EntityRef| snapshot.entities.iter().find(|e| e.entity() == entity);
    let (body, striker) = (record(victim)?, record(source)?);
    let (x, z) = mmorpg_core::trig::direction(body.facing);
    let ahead = i64::from(striker.position[0] - body.position[0]) * i64::from(x)
        + i64::from(striker.position[2] - body.position[2]) * i64::from(z);
    Some(if ahead >= 0 { 0 } else { 1 })
}

/// One projected velocity component (units per tick) in metres per second.
fn velocity_metres_per_second(units_per_tick: i8) -> f64 {
    f64::from(units_per_tick) * f64::from(mmorpg_core::TICK_HZ) / f64::from(UNITS_PER_METRE)
}

/// Metres, lifted by `scenery`'s presentation relief at the position.
fn rendered_on(scenery: &Scenery, position: [i32; 3]) -> [f32; 3] {
    let relief = scenery.height_at(position[0], position[2]);
    let [x, y, z] = position_f32(position);
    [x, y + relief as f32 / UNITS_PER_METRE as f32, z]
}

/// Where `quest`'s accept line points (#619), for `Talk_Gesture_B`: the two lines that name a
/// place to go.
fn directing_line(quest: u32) -> Option<[i32; 2]> {
    use mmorpg_core::greyhaven_vale::{lake, quests};
    // "Something stirs at Stillwater Lake, north-west of the outpost."
    // "The Redbrand bandits camp in the hollow under the northern cliffs."
    const HOLLOW: [i32; 2] = [0, -11_300];
    match quest {
        q if q == quests::SCOUT_THE_LAKE.get() => Some(lake::CENTRE),
        q if q == quests::INTO_REDBRAND_HOLLOW.get() => Some(HOLLOW),
        _ => None,
    }
}

/// Where the drawn root stands for a resident's `Sleep_Bed_*` clips, as an offset in metres from
/// its routine home (#619): the bed lies behind the figure, so the root stands the clip's
/// `lyingPelvis` depth (0.52 m) off the mattress centre toward the room, turned away from the
/// bed. Only Elden has a bed (Atlas 5.1.48). A resident without one stays upright.
fn bed_of(npc: mmorpg_core::NpcId) -> Option<[f64; 2]> {
    use mmorpg_core::greyhaven_vale::marshal_house as house;
    const LYING_PELVIS_DEPTH: f64 = 0.52;
    (npc == house::RESIDENT).then(|| {
        [
            metres(house::BED_CENTRE[0] - house::BEDSIDE[0]) - LYING_PELVIS_DEPTH,
            metres(house::BED_CENTRE[1] - house::BEDSIDE[1]),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_presented_solo_swing_and_flinch_do_not_play_twice_on_confirmation() {
        use mmorpg_client_model::solo_combat::{ProvisionalImpact, ProvisionalSwing};
        use mmorpg_core::{
            CreatureId, PlayerClass, PredictedStrike, Sex, StrikeVariant, WeaponFamily, ZoneId,
            ZoneSimulation,
        };

        let id = ZoneId::new(1);
        let content = mmorpg_core::content_for_zone(id);
        let mut zone = ZoneSimulation::with_content(id, Arc::clone(&content)).unwrap();
        zone.create_character(
            1,
            ClassChoice {
                class: PlayerClass::Warden,
                sex: Sex::Male,
            },
        )
        .unwrap();
        zone.advance_tick().unwrap();
        let mut snapshot = zone.snapshot_for_player(1).unwrap();
        let player = EntityRef::Player(1);
        let wolf = EntityRef::Creature(CreatureId::new(108));
        if snapshot
            .entities
            .iter()
            .all(|entity| entity.entity() != wolf)
        {
            let mut projected = snapshot.entities[0].clone();
            projected.kind = EntityKind::Creature;
            projected.id = wolf.id();
            projected.appearance = mmorpg_core::greyhaven_vale::units::templates::TIMBER_WOLF.get();
            snapshot.entities.push(projected);
        }
        let mut presenter =
            UnitPresenter::new(1, content, Arc::new(mmorpg_scenery::scenery_for_zone(id)));
        presenter.model_ready(Kind::Ranger, [(Kind::Ranger.clips().attack.to_owned(), 1.)]);
        let wolf_clips = Kind::Wolf.clips();
        let reacts = wolf_clips.reactions.map_or(Vec::new(), |reacts| {
            reacts
                .light
                .into_iter()
                .chain([reacts.heavy])
                .collect::<Vec<_>>()
        });
        presenter.model_ready(
            Kind::Wolf,
            reacts
                .into_iter()
                .chain(Kind::Wolf.reaction(Reaction::Chest))
                .map(|clip| (clip.to_owned(), 0.3)),
        );
        let overlay = CombatOverlay {
            swing: Some(ProvisionalSwing {
                sequence: 7,
                attack: PredictedStrike::Basic { aim: Some(0) },
                facing: 0,
                contact_ticks: 12,
                active_ticks: 0,
            }),
            impact: Some(ProvisionalImpact {
                sequence: 7,
                target: wolf,
                damage: 6,
                geometry: mmorpg_core::BladeContact {
                    offset: [15, 10, 0],
                    part: mmorpg_core::hurt::BodyPart::Torso,
                    yaw: 0,
                    rise: 0,
                },
            }),
            ..CombatOverlay::default()
        };
        presenter.predict_combat(&snapshot, overlay, 0.0);
        let played = [player, wolf].map(|unit| presenter.playbacks[&unit].actions_begun());
        assert!(played.into_iter().all(|actions| actions > 0));
        presenter.predict_combat(&snapshot, overlay, 0.1);
        snapshot.events = vec![
            ZoneEvent::StrikeBegan {
                source: player,
                family: WeaponFamily::Sword,
                variant: StrikeVariant::First,
                contact: 12,
                aim: Some(0),
            },
            ZoneEvent::DamageDealt {
                source: player,
                target: wolf,
                amount: 4,
                critical: true,
            },
        ];
        presenter.push_after_prediction(
            &snapshot,
            0.15,
            PresentedCombatEvents {
                start: Some((0, 7)),
                impact: Some((1, 7)),
                cast: None,
            },
        );
        assert_eq!(
            [player, wolf].map(|unit| presenter.playbacks[&unit].actions_begun()),
            played
        );
    }

    /// A skeleton seen after the first frame rises in `Raise` (#1704); one that vanishes near the
    /// viewer, as the zone removes a crumbled minion, lies dead where it stood through `Death`,
    /// then goes.
    #[test]
    fn a_raised_skeleton_rises_and_crumbles_where_it_stood() {
        use mmorpg_core::{MinionId, PlayerClass, Sex, ZoneId, ZoneSimulation};

        let id = ZoneId::new(1);
        let content = mmorpg_core::content_for_zone(id);
        let mut zone = ZoneSimulation::with_content(id, Arc::clone(&content)).unwrap();
        zone.create_character(
            1,
            ClassChoice {
                class: PlayerClass::Necromancer,
                sex: Sex::Male,
            },
        )
        .unwrap();
        zone.advance_tick().unwrap();
        let snapshot = zone.snapshot_for_player(1).unwrap();
        let viewer = snapshot.entities[0].clone();
        let mut skeleton = viewer.clone();
        skeleton.kind = EntityKind::Minion;
        skeleton.id = 7;
        skeleton.appearance = mmorpg_core::ability::ids::RAISE_SKELETON.get();
        let sample = |record: &EntitySnapshot, x: f32| SampledUnit {
            record: record.clone(),
            centre: [x, 1., 0.],
            yaw: 0.,
        };
        let mut presenter =
            UnitPresenter::new(1, content, Arc::new(mmorpg_scenery::scenery_for_zone(id)));
        presenter.model_ready(
            Kind::Skeleton,
            [("Idle", 3.), ("Raise", 1.5), ("Death", 1.25)].map(|(clip, s)| (clip.to_owned(), s)),
        );
        let input = |units, seconds| FrameInput {
            snapshot: &snapshot,
            units,
            viewer: Viewer::default(),
            seconds,
            dt: 1. / 60.,
            reduced_motion: false,
            bar_yaw: 0.,
        };
        let shown = |frame: &UnitFrame| {
            frame
                .imported
                .iter()
                .find(|unit| unit.entity == EntityRef::Minion(MinionId::new(7)))
                .map(|unit| (unit.animation.lower.0, unit.tint.is_some()))
        };
        let alone = [sample(&viewer, 0.)];
        let raised = [sample(&viewer, 0.), sample(&skeleton, 2.)];
        assert_eq!(shown(&presenter.frame(&input(&alone, 0.))), None);
        assert_eq!(
            shown(&presenter.frame(&input(&raised, 0.1))),
            Some(("Raise", false))
        );
        // Crumbled: drawn dead (a corpse's shade) in its `Death`, then gone.
        assert_eq!(
            shown(&presenter.frame(&input(&alone, 0.5))),
            Some(("Death", true))
        );
        assert_eq!(shown(&presenter.frame(&input(&alone, 2.4))), None);
    }

    #[test]
    fn projected_run_velocity_reads_as_the_run_speed() {
        // The projection rounds the run's units per tick; it must still read as running.
        let per_tick =
            f64::from(mmorpg_core::RUN_SPEED_UNITS_PER_SECOND) / f64::from(mmorpg_core::TICK_HZ);
        #[allow(clippy::cast_possible_truncation)]
        let projected = per_tick.round() as i8;
        let speed = velocity_metres_per_second(projected);
        assert!((speed - 6.3).abs() < 0.4, "{speed}");
        // A diagonal run whose rounded components shrink still clears the run clip's speed.
        #[allow(clippy::cast_possible_truncation)]
        let diagonal = (per_tick * std::f64::consts::FRAC_1_SQRT_2).floor() as i8;
        let speed =
            velocity_metres_per_second(diagonal).hypot(velocity_metres_per_second(diagonal));
        assert!(speed > imported::RUN_CLIP_SPEED, "{speed}");
    }

    #[test]
    fn the_companion_wolf_is_tinted_green_unlike_hostile_wolves() {
        assert_eq!(imported_tint(false, false), None);
        assert_eq!(imported_tint(false, true), Some(COMPANION_TINT));
        assert_eq!(imported_tint(true, false), Some([CORPSE_TINT; 3]));
        assert_eq!(
            imported_tint(true, true),
            Some(COMPANION_TINT.map(|c| c * CORPSE_TINT))
        );
    }
}
