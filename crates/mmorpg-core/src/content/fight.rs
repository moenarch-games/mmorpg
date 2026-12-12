//! The fresh fighting rules as content (#1896, Atlas 5.2.i1896): `content/fight/`, tuning files
//! of the loop (#1591).
//!
//! - `tuning.json`: the aim help's cones and range, what a basic hit gives the class bar, the
//!   opening a finisher or charged hit leaves, and the chain's window.
//! - `motions.json` (#1904): each weapon's stance and every motion as poses of the fighter's
//!   one skeleton ([`crate::figure`]) over time, with the span its weapon strikes in or the
//!   moment its ability leaves.
//! - `weapons/<family>.json`: what the weapon is on the skeleton, its basic chain, its moves
//!   while running forward, backing off or in the air, and its charged move by how long it was
//!   held.
//! - `classes/<class>.json`: a class's four ability slots, each with its motion, cost,
//!   cooldown, aim help and the stronger version an opening turns it into.
//!
//! A move either strikes with the weapon itself or names a catalog ability by string ID
//! (`content/abilities/` and `content/fight/moves.json`); what an effect kind does stays code.
//! A zone plays by these rules only when its content binds them
//! ([`crate::ZoneContent::with_fight_rules`]), so they are part of that content's revision.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::content::sources::{self, File, Sources, shape};
use crate::figure::{CHANNELS, Channels, Ease, Pose, channel};
use crate::{AbilityId, PlayerClass, WeaponFamily};

/// `[(stem, contents)]` of `content/fight/<directory>/<stem>.json`, compiled in.
macro_rules! fight_files {
    ($directory:literal: $($stem:literal),+ $(,)?) => {
        [$((
            $stem,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../content/fight/",
                $directory,
                "/",
                $stem,
                ".json"
            )),
        )),+]
    };
}

const TUNING: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/fight/tuning.json"
));
const TUNING_PATH: &str = "fight/tuning.json";
const MOTIONS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/fight/motions.json"
));
const MOTIONS_PATH: &str = "fight/motions.json";
/// One file per weapon family with moves; the stem is the family's name in lower case.
const WEAPONS: [(&str, &str); 3] = fight_files!("weapons": "sword", "bow", "staff");
/// One file per class with a kit; the stem is [`PlayerClass::name`].
const CLASSES: [(&str, &str); 3] = fight_files!("classes": "warden", "ranger", "arcanist");

/// A full turn in yaw units.
const TURN: u32 = 65_536;
/// The class abilities a character fights with (Atlas 5.2.i1896-7).
pub const SLOTS: usize = 4;
/// The most units one motion's weapon strikes.
pub const HITS: usize = 6;
/// The widest aim help, in degrees.
const MAX_AIM_DEGREES: u32 = 45;
/// The longest any timing of these files runs, in milliseconds.
const MAX_MS: u32 = 60_000;
/// The longest a motion runs, in milliseconds.
const MAX_MOTION_MS: u32 = 3_000;

/// How a move's aim is helped (Atlas 5.2.i1896-3).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum AimHelp {
    /// Flies or lands exactly where the reticle points.
    #[default]
    Exact,
    /// Bends at release to the enemy nearest the reticle within the magnet cone and leads its
    /// movement, then flies straight.
    Magnet,
    /// Picks its unit within the wider sticky cone; meant for ally spells.
    Sticky,
}

/// What a struck unit does besides losing health.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Reaction {
    #[default]
    Flinch,
    /// It staggers: its own action breaks.
    Stagger,
    /// It is thrown `throw_cm` along the blow.
    Knockback,
}

/// A weapon's own blow: what its motion's strike does to each unit the weapon sweeps through.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Strike {
    /// The blow's share of the weapon's damage, in percent.
    pub damage_percent: u16,
    /// How many units one motion strikes at most.
    pub cleave: u8,
    pub reaction: Reaction,
    /// How far a knockback throws, in units.
    pub throw: i32,
}

/// What a move does.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Lands {
    /// The weapon strikes what it sweeps through.
    Strike(Strike),
    /// A catalog ability: loosed when the motion releases it, or landed on the unit the
    /// motion's strike sweeps through.
    Ability(AbilityId),
}

/// One weapon move.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Move {
    /// The motion the body plays, an index of [`FightRules::motion`].
    pub motion: u8,
    pub lands: Lands,
    pub aim: AimHelp,
    /// How many times an ability is loosed at once, fanned `spread` yaw units apart.
    pub shots: u8,
    pub spread: u16,
    /// Ticks from the move's start until the next basic move may begin.
    pub recovery: u16,
    /// Whether a hit of it opens the window that empowers the next class ability.
    pub opens: bool,
}

/// A weapon's basic moves: the chain standing, and its own move while running forward, backing
/// off or in the air (the chain's next move without one).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BasicMoves {
    pub chain: [Move; 3],
    pub running: Option<Move>,
    pub backing: Option<Move>,
    pub airborne: Option<Move>,
}

/// What a weapon is on the skeleton.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum GearKind {
    /// Held by its grip in the main hand, pointing where the pose points it.
    Blade,
    /// Held near its middle in the main hand.
    Staff,
    /// A stave upright in the off hand; shots leave that hand.
    Bow,
}

/// A weapon's shape: its length and how thick its path strikes, in units.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Gear {
    pub kind: GearKind,
    pub length: i32,
    pub thickness: i32,
}

/// One weapon family under the rules.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct WeaponRules {
    pub family: WeaponFamily,
    pub gear: Gear,
    pub basic: BasicMoves,
    /// The charged move by how many ticks the input was held, shortest hold first: a release
    /// strikes with the last tier it reached, and before the first with nothing.
    pub charged: Vec<(u16, Move)>,
}

impl WeaponRules {
    /// Whether the weapon looses its moves rather than striking with itself.
    #[must_use]
    pub fn ranged(&self) -> bool {
        self.gear.kind != GearKind::Blade
    }
}

/// One class ability slot.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Slot {
    pub ability: AbilityId,
    /// What an opening turns it into.
    pub empowered: Option<AbilityId>,
    /// The motions of the two, indices of [`FightRules::motion`].
    pub motion: u8,
    pub empowered_motion: u8,
    /// Class bar spent.
    pub cost: u16,
    pub cooldown: u16,
    pub aim: AimHelp,
    /// Whether it is placed on the ground where the reticle points.
    pub placed: bool,
    /// Ticks from its start until the next move of any kind may begin.
    pub recovery: u16,
}

/// A class's kit.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ClassRules {
    pub class: PlayerClass,
    pub slots: [Slot; SLOTS],
}

/// A pose that names only some channels; the rest stay the fighter's stance.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct PosePatch {
    named: u32,
    pose: Pose,
}

impl PosePatch {
    /// The patch laid over `base`.
    #[must_use]
    pub fn over(&self, base: &Channels) -> Channels {
        let mut out = *base;
        for (index, value) in out.iter_mut().enumerate() {
            if self.named & (1 << index) != 0 {
                *value = f32::from(self.pose.0[index]);
            }
        }
        out
    }
}

/// One key of a motion: the pose reached `at` ticks in.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Key {
    pub at: u16,
    pub ease: Ease,
    pub pose: PosePatch,
}

/// Which limb a motion strikes with.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Limb {
    /// The weapon in the main hand.
    #[default]
    Weapon,
    /// The off forearm and what it carries: a shield bash.
    OffArm,
}

/// The ticks of a motion in which its limb strikes what it sweeps through: after `from`, up to
/// and including `to`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Cut {
    pub from: u16,
    pub to: u16,
    pub limb: Limb,
}

/// One motion: the body's poses over its ticks.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Motion {
    pub name: String,
    pub ticks: u16,
    /// In time order. The motion begins and ends in the fighter's stance unless a key stands
    /// at its first or last tick.
    pub keys: Vec<Key>,
    pub cut: Option<Cut>,
    /// The tick an ability leaves at; `Some(0)` resolves it with the press.
    pub release: Option<u16>,
    /// Whether what is released leaves the main hand instead of the weapon: a throw.
    pub thrown: bool,
    /// How far the body is carried ahead between the start and the end of the cut or the
    /// release, in units, unless a body stands in the way.
    pub step: i32,
}

impl Motion {
    /// The pose `at` ticks in (fractions sample between ticks), over `stance`.
    #[must_use]
    pub fn pose(&self, stance: &Channels, at: f32) -> Channels {
        let at = at.clamp(0.0, f32::from(self.ticks));
        let mut from = (0.0, *stance);
        for key in &self.keys {
            let time = f32::from(key.at);
            let pose = key.pose.over(stance);
            if at <= time {
                return blend(&from, (time, &pose), key.ease, at);
            }
            from = (time, pose);
        }
        blend(&from, (f32::from(self.ticks), stance), Ease::Smooth, at)
    }

    /// The pose a charge winds up to: the motion's first key, over `stance`.
    #[must_use]
    pub fn wound(&self, stance: &Channels) -> Channels {
        self.keys
            .first()
            .map_or(*stance, |key| key.pose.over(stance))
    }
}

/// The pose at `at` between two keyed ones. A spin that ended on whole turns starts the next
/// stretch from none, so the body does not unwind.
fn blend(from: &(f32, Channels), to: (f32, &Channels), ease: Ease, at: f32) -> Channels {
    let (start, mut pose) = *from;
    let (end, target) = to;
    if target[channel::SPIN] < pose[channel::SPIN] {
        pose[channel::SPIN] %= 360.0;
    }
    if end <= start {
        return *target;
    }
    crate::figure::mix(&pose, target, ease.of((at - start) / (end - start)))
}

/// The fresh fighting rules a zone plays by.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FightRules {
    /// The magnet and sticky cones' half-angles, in yaw units.
    pub magnet: u16,
    pub sticky: u16,
    /// How far aim help looks and an exact aim reaches, in units.
    pub range: i32,
    /// What a basic hit, and a hit that opens, gives the class bar, in percent of its maximum.
    pub gain_percent: u16,
    pub opening_gain_percent: u16,
    /// Ticks an opening lasts.
    pub opening: u16,
    /// Ticks after a chain move's recovery in which the next press continues the chain.
    pub chain_window: u16,
    motions: Vec<Motion>,
    stances: Vec<(WeaponFamily, Pose)>,
    weapons: Vec<WeaponRules>,
    classes: Vec<ClassRules>,
}

impl FightRules {
    /// The rules of `family`, if it has moves yet.
    #[must_use]
    pub fn weapon(&self, family: WeaponFamily) -> Option<&WeaponRules> {
        self.weapons.iter().find(|weapon| weapon.family == family)
    }

    /// The kit of `class`, if it has one yet.
    #[must_use]
    pub fn class(&self, class: PlayerClass) -> Option<&ClassRules> {
        self.classes.iter().find(|kit| kit.class == class)
    }

    /// Motion `index`.
    #[must_use]
    pub fn motion(&self, index: u8) -> Option<&Motion> {
        self.motions.get(usize::from(index))
    }

    /// The pose a fighter holding `family` rests in; a family without one stands straight.
    #[must_use]
    pub fn stance(&self, family: WeaponFamily) -> Pose {
        self.stances
            .iter()
            .find(|&&(of, _)| of == family)
            .map_or_else(Pose::default, |&(_, pose)| pose)
    }

    /// The weapon move that looses `ability`, in any family: a basic or charged move's hit fills
    /// the class bar, and one that `opens` leaves an opening.
    #[must_use]
    pub fn weapon_move(&self, ability: AbilityId) -> Option<Move> {
        self.weapons.iter().find_map(|weapon| {
            let basic = weapon.basic;
            basic
                .chain
                .into_iter()
                .chain(basic.running)
                .chain(basic.backing)
                .chain(basic.airborne)
                .chain(weapon.charged.iter().map(|&(_, charged)| charged))
                .find(|candidate| candidate.lands == Lands::Ability(ability))
        })
    }

    /// The rules as words for a content fingerprint, in a fixed order.
    #[must_use]
    pub(crate) fn words(&self) -> Vec<u64> {
        fn signed(value: i16) -> u64 {
            u64::from(value.cast_unsigned())
        }
        fn of_move(words: &mut Vec<u64>, one: Move) {
            words.push(u64::from(one.motion));
            match one.lands {
                Lands::Strike(strike) => words.extend([
                    1,
                    u64::from(strike.damage_percent),
                    u64::from(strike.cleave),
                    strike.reaction as u64,
                    u64::from(strike.throw.unsigned_abs()),
                ]),
                Lands::Ability(ability) => words.extend([2, u64::from(ability.get())]),
            }
            words.extend([
                one.aim as u64,
                u64::from(one.shots),
                u64::from(one.spread),
                u64::from(one.recovery),
                u64::from(one.opens),
            ]);
        }
        let mut words = vec![
            u64::from(self.magnet),
            u64::from(self.sticky),
            u64::from(self.range.unsigned_abs()),
            u64::from(self.gain_percent),
            u64::from(self.opening_gain_percent),
            u64::from(self.opening),
            u64::from(self.chain_window),
            self.motions.len() as u64,
        ];
        for motion in &self.motions {
            words.push(u64::from(motion.ticks));
            words.push(motion.keys.len() as u64);
            for key in &motion.keys {
                words.extend([
                    u64::from(key.at),
                    key.ease as u64,
                    u64::from(key.pose.named),
                ]);
                words.extend(key.pose.pose.0.map(signed));
            }
            match motion.cut {
                Some(cut) => {
                    words.extend([1, u64::from(cut.from), u64::from(cut.to), cut.limb as u64])
                }
                None => words.push(0),
            }
            words.push(motion.release.map_or(0, |at| u64::from(at) + 1));
            words.push(u64::from(motion.thrown));
            words.push(u64::from(motion.step.unsigned_abs()));
        }
        words.push(self.stances.len() as u64);
        for &(family, pose) in &self.stances {
            words.push(u64::from(family.code()));
            words.extend(pose.0.map(signed));
        }
        words.push(self.weapons.len() as u64);
        for weapon in &self.weapons {
            words.extend([
                u64::from(weapon.family.code()),
                weapon.gear.kind as u64,
                u64::from(weapon.gear.length.unsigned_abs()),
                u64::from(weapon.gear.thickness.unsigned_abs()),
            ]);
            for one in weapon.basic.chain {
                of_move(&mut words, one);
            }
            for one in [
                weapon.basic.running,
                weapon.basic.backing,
                weapon.basic.airborne,
            ] {
                words.push(u64::from(one.is_some()));
                if let Some(one) = one {
                    of_move(&mut words, one);
                }
            }
            words.push(weapon.charged.len() as u64);
            for &(hold, one) in &weapon.charged {
                words.push(u64::from(hold));
                of_move(&mut words, one);
            }
        }
        words.push(self.classes.len() as u64);
        for kit in &self.classes {
            words.push(u64::from(kit.class.code()));
            for slot in kit.slots {
                words.extend([
                    u64::from(slot.ability.get()),
                    slot.empowered.map_or(0, |ability| u64::from(ability.get())),
                    u64::from(slot.motion),
                    u64::from(slot.empowered_motion),
                    u64::from(slot.cost),
                    u64::from(slot.cooldown),
                    slot.aim as u64,
                    u64::from(slot.placed),
                    u64::from(slot.recovery),
                ]);
            }
        }
        words
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct TuningSource {
    version: u32,
    #[serde(default, rename = "note")]
    _note: sources::Note,
    aim: AimSource,
    bar: BarSource,
    opening: WindowSource,
    chain: WindowSource,
}

/// The aim help (Atlas 5.2.i1896-3).
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct AimSource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// How far from the reticle a magnet move still bends to an enemy (0–45°).
    magnet_degrees: u32,
    /// How far from the reticle a sticky move still picks its unit (0–45°).
    sticky_degrees: u32,
    /// How far aim help looks and an exact aim reaches (500–6000 cm).
    range_cm: u32,
}

/// What hits give the class bar (Atlas 5.2.i1896-5).
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct BarSource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// A basic hit's gain, in percent of the bar (1–50).
    gain_percent: u16,
    /// The gain of a hit that opens: a finisher or a charged hit (1–50).
    opening_gain_percent: u16,
}

/// A window, in milliseconds.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct WindowSource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    window_ms: u32,
}

/// The skeleton's stances and motions (#1904).
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct MotionsSource {
    version: u32,
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// The pose a fighter rests in, by weapon family in lower case.
    stances: BTreeMap<String, PoseSource>,
    /// Every motion by name.
    motions: BTreeMap<String, MotionSource>,
}

/// A pose of the skeleton, in whole degrees. A channel left out keeps the fighter's stance (in
/// a stance: zero, the body standing straight with its arms hanging).
#[derive(Clone, Copy, Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct PoseSource {
    /// The torso bows forward.
    #[serde(default)]
    lean: Option<i16>,
    /// The torso turns to the left.
    #[serde(default)]
    twist: Option<i16>,
    /// The torso tips to the left.
    #[serde(default)]
    tilt: Option<i16>,
    /// The whole body turns to the left.
    #[serde(default)]
    spin: Option<i16>,
    /// The whole body pitches forward about its hips.
    #[serde(default)]
    tumble: Option<i16>,
    /// The hips move ahead of the feet, in hundredths of the body's height.
    #[serde(default)]
    advance: Option<i16>,
    /// The head nods forward.
    #[serde(default)]
    head: Option<i16>,
    /// The main (right) arm: `[raise, out, bend, fold]`. Raise runs from hanging (0) through
    /// forward (90) to overhead (180); out swings the arm away from the body's middle; bend
    /// flexes the elbow upward in the arm's plane; fold flexes it level across the body.
    #[serde(default)]
    main_arm: Option<[i16; 4]>,
    /// The off (left) arm, as the main arm.
    #[serde(default)]
    off_arm: Option<[i16; 4]>,
    /// The main hand's weapon: `[cock, fan]`, cocked up from the forearm's line and fanned
    /// outward.
    #[serde(default)]
    weapon: Option<[i16; 2]>,
    /// The main-side (right) leg: `[swing, spread, knee]`.
    #[serde(default)]
    main_leg: Option<[i16; 3]>,
    /// The off-side (left) leg, as the main leg.
    #[serde(default)]
    off_leg: Option<[i16; 3]>,
}

impl PoseSource {
    fn patch(self) -> Result<PosePatch, String> {
        let mut patch = PosePatch::default();
        let mut set = |at: usize, values: &[i16]| -> Result<(), String> {
            for (offset, &value) in values.iter().enumerate() {
                if !(-720..=720).contains(&value) {
                    return Err(format!("an angle of {value} is outside ±720"));
                }
                patch.named |= 1 << (at + offset);
                patch.pose.0[at + offset] = value;
            }
            Ok(())
        };
        let single = [
            (channel::LEAN, self.lean),
            (channel::TWIST, self.twist),
            (channel::TILT, self.tilt),
            (channel::SPIN, self.spin),
            (channel::TUMBLE, self.tumble),
            (channel::ADVANCE, self.advance),
            (channel::HEAD, self.head),
        ];
        for (at, value) in single {
            if let Some(value) = value {
                set(at, &[value])?;
            }
        }
        if let Some(values) = self.main_arm {
            set(channel::MAIN_ARM, &values)?;
        }
        if let Some(values) = self.off_arm {
            set(channel::OFF_ARM, &values)?;
        }
        if let Some(values) = self.weapon {
            set(channel::WEAPON, &values)?;
        }
        if let Some(values) = self.main_leg {
            set(channel::MAIN_LEG, &values)?;
        }
        if let Some(values) = self.off_leg {
            set(channel::OFF_LEG, &values)?;
        }
        debug_assert!(CHANNELS <= 32);
        Ok(patch)
    }
}

/// One motion.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct MotionSource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// How long it runs (50–3000 ms).
    ms: u32,
    /// How far the body is carried ahead up to the end of the cut or the release (0–300 cm).
    #[serde(default)]
    step_cm: u32,
    /// The span its limb strikes what it sweeps through.
    #[serde(default)]
    cut: Option<CutSource>,
    /// When its ability leaves; 0 resolves it with the press. A motion has a cut or a release.
    #[serde(default)]
    release_ms: Option<u32>,
    /// Where what is released leaves from: the weapon, or the main hand for a throw.
    #[serde(default)]
    release_from: ReleaseFrom,
    /// The poses it passes through, in time order.
    keys: Vec<KeySource>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CutSource {
    from_ms: u32,
    to_ms: u32,
    #[serde(default)]
    with: Limb,
}

/// Where a release leaves from.
#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum ReleaseFrom {
    #[default]
    Weapon,
    MainHand,
}

/// How a key is approached.
#[derive(Clone, Copy, Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum EaseSource {
    #[default]
    Linear,
    /// Slow, then fast: a blow.
    In,
    /// Fast, then slow: a wind-up.
    Out,
    Smooth,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct KeySource {
    at_ms: u32,
    #[serde(default)]
    ease: EaseSource,
    pose: PoseSource,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct WeaponSource {
    version: u32,
    #[serde(default, rename = "note")]
    _note: sources::Note,
    gear: GearSource,
    /// The basic chain, three moves.
    chain: [MoveSource; 3],
    /// The basic move while running forward, backing off and in the air; the chain's next move
    /// without one.
    #[serde(default)]
    running: Option<MoveSource>,
    #[serde(default)]
    backing: Option<MoveSource>,
    #[serde(default)]
    airborne: Option<MoveSource>,
    /// The charged move's tiers, shortest hold first.
    #[serde(default)]
    charged: Vec<MoveSource>,
}

/// What the weapon is on the skeleton.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct GearSource {
    kind: GearKind,
    /// Its length (30–250 cm).
    length_cm: u32,
    /// How thick the path it strikes along is, each side of its line (1–40 cm).
    #[serde(default = "thin")]
    thickness_cm: u32,
}

const fn thin() -> u32 {
    4
}

/// One move: its motion, and either the weapon's own strike or a catalog ability by string ID.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct MoveSource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    motion: String,
    #[serde(default)]
    strike: Option<StrikeSource>,
    #[serde(default)]
    ability: Option<String>,
    #[serde(default)]
    aim: AimHelp,
    /// Loosed this many times at once (1–7), `spread_degrees` apart.
    #[serde(default = "one")]
    shots: u8,
    #[serde(default)]
    spread_degrees: u32,
    /// From the move's start until the next basic move may begin (50–5000 ms).
    recovery_ms: u32,
    #[serde(default)]
    opens: bool,
    /// A charge tier alone: the release strikes with this move once the input was held this
    /// long (50–5000 ms).
    #[serde(default)]
    hold_ms: Option<u32>,
}

/// The weapon's own blow.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct StrikeSource {
    /// Its share of the weapon's damage (10–500 %).
    damage_percent: u16,
    /// How many units one motion strikes at most (1–6).
    #[serde(default = "one")]
    cleave: u8,
    #[serde(default)]
    reaction: Reaction,
    /// How far a knockback throws (0–1000 cm).
    #[serde(default)]
    throw_cm: u32,
}

const fn one() -> u8 {
    1
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ClassSource {
    version: u32,
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// The four ability slots, in input order.
    slots: [SlotSource; SLOTS],
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct SlotSource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    ability: String,
    /// The stronger version an opening turns it into.
    #[serde(default)]
    empowered: Option<String>,
    /// The motion the body plays, and the stronger version's when it differs.
    motion: String,
    #[serde(default)]
    empowered_motion: Option<String>,
    /// Class bar spent, in percent of the bar (0–100).
    cost_percent: u16,
    #[serde(default)]
    cooldown_ms: u32,
    #[serde(default)]
    aim: AimHelp,
    /// Placed on the ground where the reticle points.
    #[serde(default)]
    placed: bool,
    /// From its start until the next move of any kind may begin (50–5000 ms).
    recovery_ms: u32,
}

fn within(value: u32, [low, high]: [u32; 2], name: &str, unit: &str) -> Result<u32, String> {
    if (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(format!("{name} {value} is outside {low}–{high} {unit}"))
    }
}

/// Milliseconds as whole ticks, rounded to the nearest.
fn ticks(ms: u32, bounds: [u32; 2], name: &str) -> Result<u16, String> {
    let ms = within(ms, bounds, name, "ms")?;
    Ok(((ms * u32::from(crate::TICK_HZ) + 500) / 1_000) as u16)
}

fn yaw(degrees: u32, name: &str) -> Result<u16, String> {
    let degrees = within(degrees, [0, MAX_AIM_DEGREES], name, "°")?;
    Ok(((degrees * TURN + 180) / 360) as u16)
}

fn ability(catalog: &crate::ability::AbilityCatalog, key: &str) -> Result<AbilityId, String> {
    catalog
        .by_key(key)
        .map(|ability| ability.id)
        .ok_or_else(|| format!("{key:?} names no ability"))
}

fn family_of(stem: &str) -> Result<WeaponFamily, String> {
    WeaponFamily::ALL
        .into_iter()
        .find(|family| family.name().eq_ignore_ascii_case(stem))
        .ok_or_else(|| format!("{stem} names no weapon family"))
}

/// The motions by name, as the loaders that name them see them.
struct Motions<'a>(&'a [Motion]);

impl Motions<'_> {
    fn index(&self, name: &str) -> Result<u8, String> {
        self.0
            .iter()
            .position(|motion| motion.name == name)
            .map(|index| index as u8)
            .ok_or_else(|| format!("{name:?} names no motion"))
    }

    fn of(&self, index: u8) -> &Motion {
        &self.0[usize::from(index)]
    }
}

fn parse_motion(name: &str, source: MotionSource) -> Result<Motion, String> {
    let whole = ticks(source.ms, [50, MAX_MOTION_MS], "ms")?;
    let inside = |ms: u32, what: &str| -> Result<u16, String> {
        let at = ticks(ms, [0, MAX_MOTION_MS], what)?;
        if at > whole {
            return Err(format!("{what} {ms} lies after the motion's end"));
        }
        Ok(at)
    };
    let mut keys: Vec<Key> = Vec::with_capacity(source.keys.len());
    for key in source.keys {
        let at = inside(key.at_ms, "at_ms")?;
        if keys.last().is_some_and(|earlier| earlier.at >= at) {
            return Err("keys follow one another in time".into());
        }
        keys.push(Key {
            at,
            ease: match key.ease {
                EaseSource::Linear => Ease::Linear,
                EaseSource::In => Ease::In,
                EaseSource::Out => Ease::Out,
                EaseSource::Smooth => Ease::Smooth,
            },
            pose: key.pose.patch()?,
        });
    }
    let cut = source
        .cut
        .map(|cut| {
            let (from, to) = (inside(cut.from_ms, "from_ms")?, inside(cut.to_ms, "to_ms")?);
            if from >= to {
                return Err("a cut ends after it begins".to_owned());
            }
            Ok(Cut {
                from,
                to,
                limb: cut.with,
            })
        })
        .transpose()?;
    let release = source
        .release_ms
        .map(|ms| inside(ms, "release_ms"))
        .transpose()?;
    if cut.is_some() == release.is_some() {
        return Err("a motion has a cut or a release, one of them".into());
    }
    Ok(Motion {
        name: name.to_owned(),
        ticks: whole,
        keys,
        cut,
        release,
        thrown: source.release_from == ReleaseFrom::MainHand,
        step: within(source.step_cm, [0, 300], "step_cm", "cm")? as i32,
    })
}

type Stances = Vec<(WeaponFamily, Pose)>;

fn parse_motions(text: &str) -> Result<(Vec<Motion>, Stances), String> {
    let source: MotionsSource = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    if source.motions.len() > usize::from(u8::MAX) {
        return Err("at most 255 motions".into());
    }
    let motions = source
        .motions
        .into_iter()
        .map(|(name, motion)| {
            parse_motion(&name, motion).map_err(|error| format!("{name}: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let stances = source
        .stances
        .into_iter()
        .map(|(stem, pose)| {
            let patch = pose.patch().map_err(|error| format!("{stem}: {error}"))?;
            Ok((family_of(&stem)?, patch.pose))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((motions, stances))
}

fn weapon_move(
    catalog: &crate::ability::AbilityCatalog,
    motions: &Motions,
    source: MoveSource,
) -> Result<Move, String> {
    let name = source.motion.clone();
    let named = |error: String| format!("{name}: {error}");
    if source.hold_ms.is_some() {
        return Err(named("only a charge tier names a hold".into()));
    }
    if !(1..=7).contains(&source.shots) {
        return Err(named("shots are 1–7".into()));
    }
    let motion = motions.index(&source.motion)?;
    let lands = match (source.strike, source.ability) {
        (Some(strike), None) => {
            if motions.of(motion).cut.is_none() {
                return Err(named("a strike needs a motion with a cut".into()));
            }
            if !(1..=HITS).contains(&usize::from(strike.cleave)) {
                return Err(named(format!("a strike cleaves 1–{HITS}")));
            }
            Lands::Strike(Strike {
                damage_percent: within(
                    u32::from(strike.damage_percent),
                    [10, 500],
                    "damage_percent",
                    "%",
                )
                .map_err(&named)? as u16,
                cleave: strike.cleave,
                reaction: strike.reaction,
                throw: within(strike.throw_cm, [0, 1_000], "throw_cm", "cm").map_err(&named)?
                    as i32,
            })
        }
        (None, Some(key)) => Lands::Ability(ability(catalog, &key)?),
        _ => {
            return Err(named(
                "a move strikes or names an ability, one of them".into(),
            ));
        }
    };
    Ok(Move {
        motion,
        lands,
        aim: source.aim,
        shots: source.shots,
        spread: yaw(source.spread_degrees, "spread_degrees").map_err(&named)?,
        recovery: ticks(source.recovery_ms, [50, 5_000], "recovery_ms").map_err(&named)?,
        opens: source.opens,
    })
}

fn parse_tuning(text: &str) -> Result<TuningSource, String> {
    let source: TuningSource = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    Ok(source)
}

fn parse_weapon(
    catalog: &crate::ability::AbilityCatalog,
    motions: &Motions,
    stem: &str,
    text: &str,
) -> Result<WeaponRules, String> {
    let source: WeaponSource = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let family = family_of(stem)?;
    let one = |source: Option<MoveSource>| {
        source
            .map(|one| weapon_move(catalog, motions, one))
            .transpose()
    };
    let [first, second, finisher] = source.chain;
    let basic = BasicMoves {
        chain: [
            weapon_move(catalog, motions, first)?,
            weapon_move(catalog, motions, second)?,
            weapon_move(catalog, motions, finisher)?,
        ],
        running: one(source.running)?,
        backing: one(source.backing)?,
        airborne: one(source.airborne)?,
    };
    let mut charged = Vec::with_capacity(source.charged.len());
    for mut tier in source.charged {
        let hold = tier
            .hold_ms
            .take()
            .ok_or_else(|| format!("{}: a charge tier names its hold", tier.motion))?;
        let hold = ticks(hold, [50, 5_000], "hold_ms")?;
        if charged.last().is_some_and(|&(earlier, _)| earlier >= hold) {
            return Err("charge tiers hold longer and longer".into());
        }
        charged.push((hold, weapon_move(catalog, motions, tier)?));
    }
    if charged.len() > 4 {
        return Err("at most four charge tiers".into());
    }
    Ok(WeaponRules {
        family,
        gear: Gear {
            kind: source.gear.kind,
            length: within(source.gear.length_cm, [30, 250], "gear.length_cm", "cm")? as i32 * 10,
            thickness: within(source.gear.thickness_cm, [1, 40], "gear.thickness_cm", "cm")? as i32
                * 10,
        },
        basic,
        charged,
    })
}

fn parse_class(
    catalog: &crate::ability::AbilityCatalog,
    motions: &Motions,
    stem: &str,
    text: &str,
) -> Result<ClassRules, String> {
    use strum::VariantArray;
    let source: ClassSource = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let class = PlayerClass::VARIANTS
        .iter()
        .copied()
        .find(|class| class.name() == stem)
        .ok_or_else(|| format!("{stem} names no class"))?;
    let mut slots = Vec::with_capacity(SLOTS);
    for slot in source.slots {
        if slot.cost_percent > 100 {
            return Err(format!("{}: a cost is at most the whole bar", slot.ability));
        }
        let cooldown = ticks(slot.cooldown_ms, [0, MAX_MS], "cooldown_ms")?;
        // A projection measures a cooldown against its ability's own in the catalogue.
        let own = catalog
            .by_key(&slot.ability)
            .map_or(0, |ability| ability.cooldown);
        if cooldown > own {
            return Err(format!(
                "{}: a slot cools down no longer than its ability does in the catalogue",
                slot.ability
            ));
        }
        let motion = motions.index(&slot.motion)?;
        slots.push(Slot {
            ability: ability(catalog, &slot.ability)?,
            empowered: slot
                .empowered
                .as_deref()
                .map(|key| ability(catalog, key))
                .transpose()?,
            motion,
            empowered_motion: slot
                .empowered_motion
                .as_deref()
                .map_or(Ok(motion), |name| motions.index(name))?,
            cost: slot.cost_percent,
            cooldown,
            aim: slot.aim,
            placed: slot.placed,
            recovery: ticks(slot.recovery_ms, [50, 5_000], "recovery_ms")?,
        });
    }
    let slots: [Slot; SLOTS] = slots
        .try_into()
        .map_err(|_| "a kit has four slots".to_owned())?;
    for (index, slot) in slots.iter().enumerate() {
        if slots[..index]
            .iter()
            .any(|other| other.ability == slot.ability)
        {
            return Err("a kit names an ability once".into());
        }
    }
    Ok(ClassRules { class, slots })
}

fn weapon_path(stem: &str) -> String {
    format!("fight/weapons/{stem}.json")
}

fn class_path(stem: &str) -> String {
    format!("fight/classes/{stem}.json")
}

/// The files the loader reads (#1591), in the order it reads them.
pub(crate) fn files() -> Vec<File> {
    let mut files = vec![
        File::new(TUNING_PATH, "fight-tuning", TUNING, shape::<TuningSource>),
        File::new(
            MOTIONS_PATH,
            "fight-motions",
            MOTIONS,
            shape::<MotionsSource>,
        ),
    ];
    files.extend(WEAPONS.iter().map(|&(stem, text)| {
        File::new(
            weapon_path(stem),
            "fight-weapon",
            text,
            shape::<WeaponSource>,
        )
    }));
    files.extend(CLASSES.iter().map(|&(stem, text)| {
        File::new(class_path(stem), "fight-class", text, shape::<ClassSource>)
    }));
    files
}

/// The fresh fighting rules of `sources`, over the ability catalogue of the same sources.
pub(crate) fn load(sources: Sources) -> Result<FightRules, String> {
    let catalog = crate::ability::load_catalog(sources)?;
    let tuning = parse_tuning(sources.text(TUNING_PATH, TUNING))
        .map_err(|error| format!("{TUNING_PATH}: {error}"))?;
    let named = |error: String| format!("{TUNING_PATH}: {error}");
    let (motions, stances) = parse_motions(sources.text(MOTIONS_PATH, MOTIONS))
        .map_err(|error| format!("{MOTIONS_PATH}: {error}"))?;
    let by_name = Motions(&motions);
    let weapons = WEAPONS
        .iter()
        .map(|&(stem, text)| {
            let path = weapon_path(stem);
            parse_weapon(&catalog, &by_name, stem, sources.text(&path, text))
                .map_err(|error| format!("{path}: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let classes = CLASSES
        .iter()
        .map(|&(stem, text)| {
            let path = class_path(stem);
            parse_class(&catalog, &by_name, stem, sources.text(&path, text))
                .map_err(|error| format!("{path}: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let percent = |value: u16, name: &str| {
        within(u32::from(value), [1, 50], name, "%")
            .map(|value| value as u16)
            .map_err(named)
    };
    Ok(FightRules {
        magnet: yaw(tuning.aim.magnet_degrees, "aim.magnet_degrees").map_err(named)?,
        sticky: yaw(tuning.aim.sticky_degrees, "aim.sticky_degrees").map_err(named)?,
        range: within(tuning.aim.range_cm, [500, 6_000], "aim.range_cm", "cm").map_err(named)?
            as i32,
        gain_percent: percent(tuning.bar.gain_percent, "bar.gain_percent")?,
        opening_gain_percent: percent(tuning.bar.opening_gain_percent, "bar.opening_gain_percent")?,
        opening: ticks(tuning.opening.window_ms, [100, 5_000], "opening.window_ms")
            .map_err(named)?,
        chain_window: ticks(tuning.chain.window_ms, [100, 5_000], "chain.window_ms")
            .map_err(named)?,
        motions,
        stances,
        weapons,
        classes,
    })
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![
        ("fight-tuning", schemars::schema_for!(TuningSource)),
        ("fight-motions", schemars::schema_for!(MotionsSource)),
        ("fight-weapon", schemars::schema_for!(WeaponSource)),
        ("fight-class", schemars::schema_for!(ClassSource)),
    ]
}

static RULES: LazyLock<FightRules> =
    LazyLock::new(|| load(sources::active()).expect("committed fight rules are valid"));

/// The fresh fighting rules of the tuning files: what a zone binds to play by them.
#[must_use]
pub fn rules() -> &'static FightRules {
    &RULES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_rules_name_three_weapons_and_three_kits() {
        let rules = rules();
        let bow = rules.weapon(WeaponFamily::Bow).expect("the bow has moves");
        assert!(bow.ranged());
        assert!(
            bow.basic.chain[2].opens,
            "the chain's last move is its finisher"
        );
        assert!(!bow.basic.chain[0].opens);
        let sword = rules.weapon(WeaponFamily::Sword).expect("sword");
        assert!(!sword.ranged());
        for one in sword.basic.chain {
            assert!(
                matches!(one.lands, Lands::Strike(_)),
                "a sword strikes itself"
            );
            assert!(rules.motion(one.motion).expect("its motion").cut.is_some());
        }
        assert!(rules.weapon(WeaponFamily::Mace).is_none());
        for class in [
            PlayerClass::Warden,
            PlayerClass::Ranger,
            PlayerClass::Arcanist,
        ] {
            let kit = rules.class(class).expect("the class has a kit");
            assert!(kit.slots.iter().any(|slot| slot.placed), "one ground move");
            assert!(kit.slots.iter().any(|slot| slot.empowered.is_some()));
        }
        assert!(rules.class(PlayerClass::Rogue).is_none());
        let Lands::Ability(shot) = bow.basic.chain[0].lands else {
            panic!("a bow looses an ability");
        };
        assert_eq!(rules.weapon_move(shot), Some(bow.basic.chain[0]));
    }

    #[test]
    fn a_motion_starts_and_ends_in_the_stance_and_passes_through_its_keys() {
        let rules = rules();
        let sword = rules.weapon(WeaponFamily::Sword).expect("sword");
        let stance = rules.stance(WeaponFamily::Sword).channels();
        let motion = rules.motion(sword.basic.chain[0].motion).expect("motion");
        assert_eq!(motion.pose(&stance, 0.0), stance);
        assert_eq!(motion.pose(&stance, f32::from(motion.ticks)), stance);
        let key = motion.keys[0];
        assert_eq!(
            motion.pose(&stance, f32::from(key.at)),
            key.pose.over(&stance)
        );
    }

    #[test]
    fn loading_refuses_what_the_tables_get_wrong() {
        let catalog: &crate::ability::AbilityCatalog = &crate::ABILITY_CATALOG;
        let (motions, _) = parse_motions(MOTIONS).expect("committed motions");
        let motions = Motions(&motions);
        let bow = WEAPONS[1].1;
        let swap = |text: &str, from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            text.replacen(from, to, 1)
        };
        let unknown = swap(bow, "\"quick-shot\"", "\"slow-shot\"");
        assert!(
            parse_weapon(catalog, &motions, "bow", &unknown)
                .expect_err("refused")
                .contains("names no ability")
        );
        assert!(
            parse_weapon(catalog, &motions, "club", bow)
                .expect_err("refused")
                .contains("no weapon family")
        );
        let unmoved = swap(bow, "\"motion\": \"bow-shot\"", "\"motion\": \"bow-dance\"");
        assert!(
            parse_weapon(catalog, &motions, "bow", &unmoved)
                .expect_err("refused")
                .contains("names no motion")
        );
        let warden = CLASSES[0].1;
        let costly = swap(warden, "\"cost_percent\": 25", "\"cost_percent\": 250");
        assert!(
            parse_class(catalog, &motions, "warden", &costly)
                .expect_err("refused")
                .contains("whole bar")
        );
        let both = swap(MOTIONS, "\"cut\":", "\"release_ms\": 10, \"cut\":");
        assert!(
            parse_motions(&both)
                .expect_err("refused")
                .contains("one of them")
        );
    }
}
