//! The fight data as it is written: the four kinds of file under `content/fight/`.
//!
//! - `tuning.json`: the aim help's cones and range, what a hit gives the class bar, the
//!   opening a finisher or charged hit leaves, the chain's window and the feel of commitment.
//! - `motions.json`: each weapon's stance and every motion as poses of the one skeleton
//!   ([`crate::figure`]) over time, with the span its limb strikes in or the moment its shot
//!   leaves.
//! - `weapons/<name>.json`: what the weapon is on the skeleton, its basic chain, its moves
//!   while running forward, backing off or in the air, its charged move by how long it was
//!   held, and what it changes in its class's slots, always or only without a shield.
//! - `classes/<name>.json`: a class's four ability slots, each with its motion, cost,
//!   cooldown, aim help and the stronger version an opening turns it into.
//!
//! These structs only read: every key of the files is named here, an unknown key is an error,
//! and `note` is documentation that is read past. [`crate::Rules`] compiles them. Times are
//! milliseconds, lengths centimetres, angles whole degrees. An ability is a string ID this
//! crate never looks up: the host knows what it does.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::IgnoredAny;

/// `tuning.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tuning {
    pub version: u32,
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub aim: Aim,
    pub bar: Bar,
    pub opening: Window,
    pub chain: Window,
    pub feel: Feel,
}

/// The aim help (Atlas 5.2.i1896-3).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aim {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    /// How far from the reticle a magnet move still bends to an enemy.
    pub magnet_degrees: u16,
    /// How far from the reticle a sticky move still picks its unit.
    pub sticky_degrees: u16,
    /// How far aim help looks and an exact aim reaches.
    pub range_cm: u32,
}

/// What hits give the class bar, in percent of the bar (Atlas 5.2.i1896-5).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bar {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub gain_percent: u16,
    /// The gain of a hit that opens: a finisher or a charged hit.
    pub opening_gain_percent: u16,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub window_ms: u32,
}

/// How much a move commits its fighter (owner review 2026-12-12).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feel {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    /// Stretches every motion, recovery and hold of these files: 100 plays them as written.
    pub pace_percent: u16,
    pub windup_turn_degrees_per_second: u16,
    pub cut_turn_degrees_per_second: u16,
    /// The share of running speed left from the press to the end of the cut or the release.
    pub strike_move_percent: u16,
    /// How much of ground steering is left in the air.
    pub air_control_percent: u16,
    /// The share of running speed left when backing straight off.
    #[serde(default = "all")]
    pub back_move_percent: u16,
    /// How much of the look's up and down a strike follows.
    #[serde(default)]
    pub strike_pitch_percent: u16,
}

const fn all() -> u16 {
    100
}

/// `motions.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motions {
    pub version: u32,
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    /// The pose a fighter rests in, by weapon name.
    pub stances: BTreeMap<String, Pose>,
    pub motions: BTreeMap<String, Motion>,
}

/// A pose of the skeleton, in whole degrees. A channel left out keeps the fighter's stance (in
/// a stance: zero, the body standing straight with its arms hanging).
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub lean: Option<i16>,
    pub twist: Option<i16>,
    pub tilt: Option<i16>,
    pub spin: Option<i16>,
    pub tumble: Option<i16>,
    /// Hundredths of the body's height.
    pub advance: Option<i16>,
    pub head: Option<i16>,
    /// `[raise, out, bend, fold]`.
    pub main_arm: Option<[i16; 4]>,
    pub off_arm: Option<[i16; 4]>,
    /// `[cock, fan]` from the main forearm's line.
    pub weapon: Option<[i16; 2]>,
    /// `[swing, spread, knee]`.
    pub main_leg: Option<[i16; 3]>,
    pub off_leg: Option<[i16; 3]>,
    /// `[cock, fan]` of a second weapon, from the off forearm's line.
    pub off_weapon: Option<[i16; 2]>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub ms: u32,
    /// How far the body is carried ahead up to the end of the cut or the release; negative
    /// carries it back.
    #[serde(default)]
    pub step_cm: i32,
    #[serde(default)]
    pub cut: Option<Cut>,
    /// When its ability leaves; 0 looses it with the press.
    #[serde(default)]
    pub release_ms: Option<u32>,
    #[serde(default)]
    pub release_from: ReleaseFrom,
    /// The poses it passes through, in time order.
    pub keys: Vec<Key>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub from_ms: u32,
    pub to_ms: u32,
    #[serde(default)]
    pub with: Limb,
}

/// Which limb a cut strikes with.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Limb {
    #[default]
    Weapon,
    OffArm,
    OffWeapon,
    Both,
}

/// Where a release leaves from: the weapon, or the main hand for a throw.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum ReleaseFrom {
    #[default]
    Weapon,
    MainHand,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ease {
    #[default]
    Linear,
    In,
    Out,
    Smooth,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub at_ms: u32,
    #[serde(default)]
    pub ease: Ease,
    pub pose: Pose,
}

/// `weapons/<name>.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weapon {
    pub version: u32,
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub gear: Gear,
    /// How far its shots fly and its aim reaches.
    #[serde(default = "range")]
    pub range_cm: u32,
    /// The basic chain; the last move is its finisher.
    pub chain: [Move; 3],
    /// What this weapon changes in its class's slots, in slot order: each key named here
    /// replaces the class's.
    #[serde(default)]
    pub slots: Vec<SlotChange>,
    /// The basic move while running forward, backing off and in the air; the chain's next move
    /// without one.
    #[serde(default)]
    pub running: Option<Move>,
    #[serde(default)]
    pub backing: Option<Move>,
    #[serde(default)]
    pub airborne: Option<Move>,
    /// The charged move's tiers, shortest hold first.
    #[serde(default)]
    pub charged: Vec<Move>,
}

const fn range() -> u32 {
    3400
}

/// What the weapon is on the skeleton.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gear {
    pub kind: GearKind,
    pub length_cm: u32,
    /// How thick the path it strikes along is, each side of its line.
    #[serde(default = "thin")]
    pub thickness_cm: u32,
    /// How much of its length lies behind the main hand.
    #[serde(default)]
    pub butt_cm: u32,
    /// One in each hand.
    #[serde(default)]
    pub dual: bool,
    /// Held in both hands, the off hand `off_grip_cm` along from the main hand.
    #[serde(default)]
    pub two_handed: bool,
    #[serde(default)]
    pub off_grip_cm: i32,
}

const fn thin() -> u32 {
    4
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GearKind {
    Fists,
    Blade,
    Axe,
    Mace,
    Club,
    Staff,
    Wand,
    Bow,
}

/// One move: its motion, and the weapon's own strike or an ability by string ID.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub motion: String,
    #[serde(default)]
    pub strike: Option<Strike>,
    #[serde(default)]
    pub ability: Option<String>,
    #[serde(default)]
    pub aim: AimHelp,
    /// Loosed this many times at once, `spread_degrees` apart.
    #[serde(default = "one")]
    pub shots: u8,
    #[serde(default)]
    pub spread_degrees: u16,
    /// From the move's start until the next basic move may begin.
    pub recovery_ms: u32,
    /// A hit of it gives the opening gain and opens the window.
    #[serde(default)]
    pub opens: bool,
    /// A charge tier alone: the release strikes with this move once the input was held longer
    /// than this.
    #[serde(default)]
    pub hold_ms: Option<u32>,
}

const fn one() -> u8 {
    1
}

/// How a move's aim is helped.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum AimHelp {
    /// Flies or lands where the reticle points.
    #[default]
    Exact,
    /// Bends at release to the enemy nearest the reticle inside the magnet cone and leads it.
    Magnet,
    /// Picks its unit within the wider sticky cone.
    Sticky,
}

/// The weapon's own blow.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strike {
    /// Its share of the weapon's damage.
    pub damage_percent: u16,
    /// How many units one motion strikes at most.
    #[serde(default = "one")]
    pub cleave: u8,
    #[serde(default)]
    pub reaction: Reaction,
    /// How far a knockback throws.
    #[serde(default)]
    pub throw_cm: u32,
}

/// What a blow does to the body it lands on, beyond its damage.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Reaction {
    #[default]
    None,
    Stagger,
    Knockback,
}

/// `classes/<name>.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub version: u32,
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    /// The four ability slots, in input order.
    pub slots: [Slot; crate::SLOTS],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    /// This slot accepts the equipped weapon's matching substitution.
    #[serde(default)]
    pub weapon_override: bool,
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub ability: String,
    /// The stronger version an opening turns it into.
    #[serde(default)]
    pub empowered: Option<String>,
    /// The motion the body plays, and the stronger version's when it differs.
    pub motion: String,
    #[serde(default)]
    pub empowered_motion: Option<String>,
    /// Class bar spent, in percent of the bar.
    pub cost_percent: u16,
    #[serde(default)]
    pub cooldown_ms: u32,
    #[serde(default)]
    pub aim: AimHelp,
    /// Placed on the ground: the press holds a ring, the release casts where it lies.
    #[serde(default)]
    pub placed: bool,
    /// From its start until the next move of any kind may begin.
    pub recovery_ms: u32,
}

/// What a weapon changes in one slot of its class.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotChange {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    /// The change holds only while no shield is on the off arm: with one, the class's slot
    /// stays as it is.
    #[serde(default)]
    pub without_shield: bool,
    pub ability: Option<String>,
    pub empowered: Option<String>,
    pub motion: Option<String>,
    pub empowered_motion: Option<String>,
    pub cost_percent: Option<u16>,
    pub cooldown_ms: Option<u32>,
    pub aim: Option<AimHelp>,
    pub placed: Option<bool>,
    pub recovery_ms: Option<u32>,
}

impl Slot {
    /// The slot with `change` laid over it.
    #[must_use]
    pub fn changed(&self, change: &SlotChange) -> Self {
        let mut slot = self.clone();
        let SlotChange {
            _note: _,
            without_shield: _,
            ability,
            empowered,
            motion,
            empowered_motion,
            cost_percent,
            cooldown_ms,
            aim,
            placed,
            recovery_ms,
        } = change.clone();
        if let Some(ability) = ability {
            slot.ability = ability;
        }
        slot.empowered = empowered.or(slot.empowered);
        if let Some(motion) = motion {
            slot.motion = motion;
        }
        slot.empowered_motion = empowered_motion.or(slot.empowered_motion);
        slot.cost_percent = cost_percent.unwrap_or(slot.cost_percent);
        slot.cooldown_ms = cooldown_ms.unwrap_or(slot.cooldown_ms);
        slot.aim = aim.unwrap_or(slot.aim);
        slot.placed = placed.unwrap_or(slot.placed);
        slot.recovery_ms = recovery_ms.unwrap_or(slot.recovery_ms);
        slot
    }
}

/// `foes.json` (#1916): the bodies and attacks of the creatures that fight on a skeleton, by
/// name. A creature template names the one it is; when it attacks is its host's.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Foes {
    pub version: u32,
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub foes: BTreeMap<String, Foe>,
}

/// One foe: its body, what its host's AI reads of it, and its attacks.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Foe {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub body: FoeBody,
    /// Optional motion up to contact for the host's interruptible special.
    #[serde(default)]
    pub special_motion: Option<String>,
    /// How near (centre to centre) it comes before it begins an attack.
    pub reach_cm: u32,
    /// How fast it closes in, and how fast it turns toward what it fights.
    pub speed_cm_per_second: u32,
    pub turn_degrees_per_second: f32,
    /// How long after one attack began the next may begin, at least and at most.
    pub cooldown_ms: [u32; 2],
    /// The share of its attacks that are its heavy one, where it has one.
    #[serde(default)]
    pub heavy_percent: u8,
    /// How fast it still turns while a motion winds up, and how long before the cut it stops.
    #[serde(default)]
    pub windup_turn_degrees_per_second: f32,
    #[serde(default)]
    pub turn_stops_before_cut_ms: u32,
    pub attacks: Vec<FoeAttack>,
}

/// What a foe's body is.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub enum FoeBody {
    /// The fighter's skeleton, resting in `stance` (one of `motions.json`'s), holding `gear`.
    Humanoid {
        stance: String,
        height_cm: u32,
        gear: Gear,
    },
    /// A wolf's capsules: body, neck and head, four legs, tail, in metres as written.
    Wolf {},
}

/// One attack of a foe: a motion of its skeleton, or a beast's lunge.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoeAttack {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    pub name: String,
    /// The heavy attack, chosen by the foe's `heavy_percent`.
    #[serde(default)]
    pub heavy: bool,
    /// Its share of the foe's damage, and what it does to the body it lands on.
    pub damage_percent: u16,
    #[serde(default)]
    pub reaction: Reaction,
    #[serde(default)]
    pub throw_cm: u32,
    /// A motion of `motions.json`, whose cut strikes with the weapon.
    #[serde(default)]
    pub motion: Option<String>,
    /// Or a beast's lunge.
    #[serde(default)]
    pub lunge: Option<Lunge>,
    /// A ground ring a heavy blow shows from its start and lands as its cut ends.
    #[serde(default)]
    pub ring: Option<Ring>,
}

/// A beast's lunge: it crouches (the tell), turning toward its prey, springs along its facing
/// with its head (the bite) and recovers. Its phases are real time, not paced.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lunge {
    #[serde(default, rename = "note")]
    _note: IgnoredAny,
    /// The crouch deepens over `crouch_ms`; the beast turns at `turn_degrees_per_second` for
    /// `turn_ms`, then holds its aim; it springs after `wind_ms`.
    pub crouch_ms: u32,
    pub turn_ms: u32,
    pub turn_degrees_per_second: f32,
    pub wind_ms: u32,
    /// It springs for `lunge_ms` at `lunge_cm_per_second`, out of the crouch and into full
    /// stretch over `tense_ms`.
    pub lunge_ms: u32,
    pub lunge_cm_per_second: u32,
    pub tense_ms: u32,
    /// It recovers for `recover_ms`, its stretch settling over `settle_ms`.
    pub recover_ms: u32,
    pub settle_ms: u32,
}

/// A heavy blow's ground ring: `ahead_cm` in front of the foe, following it until
/// `follows_until_before_cut_ms` before the cut, landing on what stands on the ground inside it
/// as the cut ends.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ring {
    pub radius_cm: u32,
    pub ahead_cm: u32,
    pub follows_until_before_cut_ms: u32,
    pub damage_percent: u16,
    #[serde(default)]
    pub reaction: Reaction,
    #[serde(default)]
    pub throw_cm: u32,
}
