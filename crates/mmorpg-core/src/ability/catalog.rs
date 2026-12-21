//! The ability catalogue (#1231, #1596): every class and creature ability, authored as data and
//! parsed once.
//!
//! - `content/abilities/<class>.json`: one playable class's kit, keyed by each ability's stable
//!   string ID. The kits belong to the zone simulation rather than to one world: Greyhaven and
//!   Battle Royale's arenas both play them (Atlas 5.5.16, 5.5.17).
//! - `content/greyhaven/abilities/creatures.json`: the specials Greyhaven's creatures use.
//!
//! An ability's numbers and lists are data: its numeric ID (the wire, records and the content
//! revision name it by that), name, learn level, cost, cast or channel time, cooldown, range,
//! projectile and its effect's numbers. What an effect kind does stays code ([`AbilityEffect`]).
//! The files are compiled in (no file I/O at run time, so WASM and replays see the same content)
//! and read through [`crate::content::sources`], so the tuning loop (#1591) checks them and the
//! browser's dev build can lay edited ones over them; a test checks the class list matches the
//! directory. Loading checks the IDs run 1..=N, the string IDs are unique, and every [`ids`]
//! handle code names is the ability its string ID says.
//! The types it is made of are [`super`]'s; its byte encoding for content identity is
//! `identity.rs`'s.

use std::ops::Deref;
use std::sync::LazyLock;

use serde::Deserialize;
use strum::VariantArray;

use super::*;
use crate::content::entries::Entries;
use crate::content::sources::{self, File, Sources, shape};

/// `[(class name, contents)]` of `content/abilities/<class>.json`, compiled in.
macro_rules! class_files {
    ($($stem:literal),+ $(,)?) => {
        [$((
            $stem,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../content/abilities/",
                $stem,
                ".json"
            )),
        )),+]
    };
}

/// One file per playable class; the stem is [`PlayerClass::name`].
const CLASSES: [(&str, &str); 7] = class_files!(
    "warden",
    "ranger",
    "arcanist",
    "necromancer",
    "rogue",
    "cleric",
    "druid",
);

/// Greyhaven's creature specials.
const CREATURES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/abilities/creatures.json"
));

/// The shared statuses combos apply (#1771): Chilled, Exposed, Judged and a bite's bleed.
const STATUSES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/abilities/statuses.json"
));

/// The statuses' path under `content/`, beside the class files but no class.
const STATUSES_PATH: &str = "abilities/statuses.json";

/// The fresh fighting rules' moves (#1896): weapon basics, charged moves and the stronger
/// versions of class abilities, used only through [`crate::fight`]'s tables.
const FIGHT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/fight/moves.json"
));

/// The fight moves' path under `content/`.
const FIGHT_PATH: &str = "fight/moves.json";

pub mod ids {
    use super::AbilityId;

    pub const ICE_WALL: AbilityId = AbilityId::new(49);
    pub const EARTH_PILLAR: AbilityId = AbilityId::new(50);
    pub const HEROIC_STRIKE: AbilityId = AbilityId::new(1);
    pub const SHIELD_BASH: AbilityId = AbilityId::new(2);
    pub const RALLYING_CRY: AbilityId = AbilityId::new(3);
    pub const CLEAVE: AbilityId = AbilityId::new(4);
    pub const AIMED_SHOT: AbilityId = AbilityId::new(5);
    pub const SERPENT_STING: AbilityId = AbilityId::new(6);
    pub const CONCUSSIVE_SHOT: AbilityId = AbilityId::new(7);
    pub const RAPID_FIRE: AbilityId = AbilityId::new(8);
    pub const FIREBOLT: AbilityId = AbilityId::new(9);
    pub const FROST_NOVA: AbilityId = AbilityId::new(10);
    pub const ARCANE_BARRIER: AbilityId = AbilityId::new(11);
    pub const BLIZZARD: AbilityId = AbilityId::new(12);
    pub const MUCK_BOLT: AbilityId = AbilityId::new(13);
    pub const CRUDE_BANDAGE: AbilityId = AbilityId::new(14);
    pub const CROSSBOW_BOLT: AbilityId = AbilityId::new(15);
    pub const FIRE_BLAST: AbilityId = AbilityId::new(16);
    pub const CHARGE: AbilityId = AbilityId::new(17);
    pub const STOMP: AbilityId = AbilityId::new(18);
    pub const PIERCING_SHOT: AbilityId = AbilityId::new(19);
    pub const RICOCHET_SHOT: AbilityId = AbilityId::new(20);
    pub const FROST_BREATH: AbilityId = AbilityId::new(21);
    pub const LIGHTNING_BEAM: AbilityId = AbilityId::new(22);
    pub const CHAIN_LIGHTNING: AbilityId = AbilityId::new(23);
    pub const REDBRAND_WHIRL: AbilityId = AbilityId::new(24);
    /// The Redbrand Brute's slow, telegraphed overhead smash (#160).
    pub const OVERHEAD_SMASH: AbilityId = AbilityId::new(25);
    pub const SHADOW_BOLT: AbilityId = AbilityId::new(26);
    pub const CORRUPTION: AbilityId = AbilityId::new(27);
    pub const DRAIN_LIFE: AbilityId = AbilityId::new(28);
    pub const BONE_SHIELD: AbilityId = AbilityId::new(29);
    pub const SINISTER_STRIKE: AbilityId = AbilityId::new(30);
    pub const POISONED_BLADE: AbilityId = AbilityId::new(31);
    pub const GOUGE: AbilityId = AbilityId::new(32);
    pub const ADRENALINE_RUSH: AbilityId = AbilityId::new(33);
    pub const SMITE: AbilityId = AbilityId::new(34);
    pub const RENEW: AbilityId = AbilityId::new(35);
    pub const HOLY_BEAM: AbilityId = AbilityId::new(36);
    pub const DIVINE_SHIELD: AbilityId = AbilityId::new(37);
    pub const WRATH: AbilityId = AbilityId::new(38);
    pub const ENTANGLING_ROOTS: AbilityId = AbilityId::new(39);
    pub const REJUVENATION: AbilityId = AbilityId::new(40);
    pub const BARKSKIN: AbilityId = AbilityId::new(41);
    /// The Rogue's thrown weapons (#290).
    pub const THROWING_KNIFE: AbilityId = AbilityId::new(42);
    pub const VENOM_FLASK: AbilityId = AbilityId::new(43);
    pub const BLASTING_BOMB: AbilityId = AbilityId::new(44);
    pub const RAISE_SKELETON: AbilityId = AbilityId::new(45);
    /// The Druid's pet companion (#296).
    pub const CALL_COMPANION: AbilityId = AbilityId::new(46);
    /// Captain Ulric Thorn's telegraphed area attacks (#404 part 3).
    pub const REAVERS_SWEEP: AbilityId = AbilityId::new(47);
    pub const LAST_COMMAND: AbilityId = AbilityId::new(48);
    /// The movement kit (#294).
    pub const HEROIC_LEAP: AbilityId = AbilityId::new(51);
    pub const GRAPPLING_HOOK: AbilityId = AbilityId::new(52);
    pub const BLINK: AbilityId = AbilityId::new(53);
    /// The Necromancer's corpse payoffs (#935).
    pub const RAISE_DEAD: AbilityId = AbilityId::new(54);
    pub const CORPSE_BURST: AbilityId = AbilityId::new(55);
    /// The Cleric's reckoning (#936).
    pub const DIVINE_RECKONING: AbilityId = AbilityId::new(56);
    /// The Redbrand signaler's horn call for help (#952).
    pub const SIGNAL_HORN: AbilityId = AbilityId::new(57);
    /// The Druid's wolf form (#957) and the bite it alone may use.
    pub const WOLF_FORM: AbilityId = AbilityId::new(58);
    pub const SAVAGE_BITE: AbilityId = AbilityId::new(59);
    /// The bog toad's spat glob (#1000), a creature's shot.
    pub const BOG_SPIT: AbilityId = AbilityId::new(60);
    /// The Rogue's thrown smoke cloud (#949).
    pub const SMOKE_BOMB: AbilityId = AbilityId::new(61);
    /// The shared statuses class combos apply (#1771).
    pub const CHILLED: AbilityId = AbilityId::new(62);
    pub const EXPOSED: AbilityId = AbilityId::new(63);
    pub const JUDGED: AbilityId = AbilityId::new(64);
    pub const BLEED: AbilityId = AbilityId::new(65);
}

/// The abilities code names by handle, with their string IDs; loading checks each pair.
const HANDLES: [(&str, AbilityId); 65] = [
    ("heroic-strike", ids::HEROIC_STRIKE),
    ("shield-bash", ids::SHIELD_BASH),
    ("rallying-cry", ids::RALLYING_CRY),
    ("cleave", ids::CLEAVE),
    ("aimed-shot", ids::AIMED_SHOT),
    ("serpent-sting", ids::SERPENT_STING),
    ("concussive-shot", ids::CONCUSSIVE_SHOT),
    ("rapid-fire", ids::RAPID_FIRE),
    ("firebolt", ids::FIREBOLT),
    ("frost-nova", ids::FROST_NOVA),
    ("arcane-barrier", ids::ARCANE_BARRIER),
    ("blizzard", ids::BLIZZARD),
    ("muck-bolt", ids::MUCK_BOLT),
    ("crude-bandage", ids::CRUDE_BANDAGE),
    ("crossbow-bolt", ids::CROSSBOW_BOLT),
    ("fire-blast", ids::FIRE_BLAST),
    ("charge", ids::CHARGE),
    ("stomp", ids::STOMP),
    ("piercing-shot", ids::PIERCING_SHOT),
    ("ricochet-shot", ids::RICOCHET_SHOT),
    ("frost-breath", ids::FROST_BREATH),
    ("lightning-beam", ids::LIGHTNING_BEAM),
    ("chain-lightning", ids::CHAIN_LIGHTNING),
    ("redbrand-whirl", ids::REDBRAND_WHIRL),
    ("overhead-smash", ids::OVERHEAD_SMASH),
    ("shadow-bolt", ids::SHADOW_BOLT),
    ("corruption", ids::CORRUPTION),
    ("drain-life", ids::DRAIN_LIFE),
    ("bone-shield", ids::BONE_SHIELD),
    ("sinister-strike", ids::SINISTER_STRIKE),
    ("poisoned-blade", ids::POISONED_BLADE),
    ("gouge", ids::GOUGE),
    ("adrenaline-rush", ids::ADRENALINE_RUSH),
    ("smite", ids::SMITE),
    ("renew", ids::RENEW),
    ("holy-beam", ids::HOLY_BEAM),
    ("divine-shield", ids::DIVINE_SHIELD),
    ("wrath", ids::WRATH),
    ("entangling-roots", ids::ENTANGLING_ROOTS),
    ("rejuvenation", ids::REJUVENATION),
    ("barkskin", ids::BARKSKIN),
    ("throwing-knife", ids::THROWING_KNIFE),
    ("venom-flask", ids::VENOM_FLASK),
    ("blasting-bomb", ids::BLASTING_BOMB),
    ("raise-skeleton", ids::RAISE_SKELETON),
    ("call-companion", ids::CALL_COMPANION),
    ("reavers-sweep", ids::REAVERS_SWEEP),
    ("last-command", ids::LAST_COMMAND),
    ("ice-wall", ids::ICE_WALL),
    ("earth-pillar", ids::EARTH_PILLAR),
    ("heroic-leap", ids::HEROIC_LEAP),
    ("grappling-hook", ids::GRAPPLING_HOOK),
    ("blink", ids::BLINK),
    ("raise-dead", ids::RAISE_DEAD),
    ("corpse-burst", ids::CORPSE_BURST),
    ("divine-reckoning", ids::DIVINE_RECKONING),
    ("signal-horn", ids::SIGNAL_HORN),
    ("wolf-form", ids::WOLF_FORM),
    ("savage-bite", ids::SAVAGE_BITE),
    ("bog-spit", ids::BOG_SPIT),
    ("smoke-bomb", ids::SMOKE_BOMB),
    ("chilled", ids::CHILLED),
    ("exposed", ids::EXPOSED),
    ("judged", ids::JUDGED),
    ("bleed", ids::BLEED),
];

/// Every ability, ordered by ID (row `i` has ID `i + 1`), with its string ID. It dereferences to
/// the abilities.
#[derive(Debug)]
pub struct AbilityCatalog {
    abilities: Vec<Ability>,
    keys: Vec<&'static str>,
}

impl AbilityCatalog {
    /// The stable string ID of ability `id`, as its content file names it.
    #[must_use]
    pub fn key(&self, id: AbilityId) -> Option<&'static str> {
        self.keys
            .get(usize::try_from(id.get().checked_sub(1)?).ok()?)
            .copied()
    }

    /// The ability whose stable string ID is `key`.
    #[must_use]
    pub fn by_key(&self, key: &str) -> Option<&Ability> {
        let index = self.keys.iter().position(|other| *other == key)?;
        self.abilities.get(index)
    }
}

impl Deref for AbilityCatalog {
    type Target = [Ability];

    fn deref(&self) -> &[Ability] {
        &self.abilities
    }
}

/// Every ability, parsed once from the content files.
pub static ABILITY_CATALOG: LazyLock<AbilityCatalog> =
    LazyLock::new(|| load(sources::active()).expect("committed ability catalogue is valid"));

/// `abilities/<class>.json`.
fn class_path(stem: &str) -> String {
    format!("abilities/{stem}.json")
}

/// The creature specials' path under `content/`.
const CREATURES_PATH: &str = "greyhaven/abilities/creatures.json";

/// The files the loader reads (#1591), in the order it reads them.
pub(crate) fn files() -> Vec<File> {
    let mut files: Vec<File> = CLASSES
        .iter()
        .map(|&(stem, text)| File::new(class_path(stem), "abilities", text, shape::<FileSource>))
        .collect();
    files.push(File::new(
        CREATURES_PATH,
        "abilities",
        CREATURES,
        shape::<FileSource>,
    ));
    files.push(File::new(
        STATUSES_PATH,
        "abilities",
        STATUSES,
        shape::<FileSource>,
    ));
    files.push(File::new(
        FIGHT_PATH,
        "abilities",
        FIGHT,
        shape::<FileSource>,
    ));
    files
}

/// The catalogue of `sources`, as [`crate::content_sources::check`] loads it.
///
/// # Errors
///
/// What the class or creature ability files get wrong, named by path.
pub fn load(sources: Sources) -> Result<AbilityCatalog, String> {
    let classes: Vec<(&str, &str)> = CLASSES
        .iter()
        .map(|&(stem, text)| (stem, sources.text(&class_path(stem), text)))
        .collect();
    parse_catalog(
        &classes,
        sources.text(CREATURES_PATH, CREATURES),
        sources.text(STATUSES_PATH, STATUSES),
        sources.text(FIGHT_PATH, FIGHT),
    )
}

#[cfg(feature = "schemas")]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("abilities", schemars::schema_for!(FileSource))]
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct FileSource {
    version: u32,
    #[serde(default, rename = "note")]
    _note: crate::content::sources::Note,
    abilities: Entries<AbilitySource>,
}

/// One ability. Durations are milliseconds and lengths game units (centimetres); a class
/// ability names its learn level and cost, a creature's has neither, and a status (#1771) has
/// no range either.
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct AbilitySource {
    id: u32,
    name: String,
    #[serde(default, rename = "note")]
    _note: crate::content::sources::Note,
    #[serde(default)]
    learn_level: Option<u8>,
    #[serde(default)]
    cost: Option<u16>,
    /// A cast time; without it or `channel_ms` the ability is instant.
    #[serde(default)]
    cast_ms: Option<u32>,
    #[serde(default)]
    channel_ms: Option<u32>,
    #[serde(default)]
    cooldown_ms: u32,
    #[serde(default)]
    range: Option<RangeSource>,
    #[serde(default)]
    projectile: Option<ProjectileSource>,
    effect: EffectSource,
    /// Its combos (#1771): "if the unit it lands on bears this, the hit gains that".
    #[serde(default)]
    combos: Vec<ComboSource>,
}

/// One combo (#1771): an optional condition and the payoffs it unlocks. Omitted payoffs are
/// neutral.
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ComboSource {
    /// The tooltip's name for it: `Shatter`.
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "note")]
    _note: crate::content::sources::Note,
    /// Without it the payoff always applies.
    #[serde(default)]
    when: Option<WhenSource>,
    #[serde(default)]
    damage_percent: Option<u16>,
    #[serde(default)]
    cooldown_percent: Option<u16>,
    #[serde(default)]
    extra_jumps: u8,
    #[serde(default)]
    refund: u16,
    #[serde(default)]
    leech_percent: u16,
    #[serde(default)]
    consume: bool,
    #[serde(default)]
    detonate: bool,
    #[serde(default)]
    refresh: bool,
    /// A status's string ID.
    #[serde(default)]
    apply: Option<String>,
}

/// A combo's condition: `{ "status": "root" }` (any caster's) or `{ "aura": "serpent-sting" }`
/// (the caster's own).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
enum WhenSource {
    Status(StatusSource),
    Aura(String),
}

/// An aura kind as content names it.
#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum StatusSource {
    DamageOverTime,
    HealOverTime,
    Absorb,
    Root,
    Snare,
    Stun,
    Haste,
    Corpse,
    Shapeshift,
    Chilled,
    Exposed,
    Judged,
}

impl StatusSource {
    const fn kind(self) -> AuraKind {
        match self {
            Self::DamageOverTime => AuraKind::DamageOverTime,
            Self::HealOverTime => AuraKind::HealOverTime,
            Self::Absorb => AuraKind::Absorb,
            Self::Root => AuraKind::Root,
            Self::Snare => AuraKind::Snare,
            Self::Stun => AuraKind::Stun,
            Self::Haste => AuraKind::Haste,
            Self::Corpse => AuraKind::Corpse,
            Self::Shapeshift => AuraKind::Shapeshift,
            Self::Chilled => AuraKind::Chilled,
            Self::Exposed => AuraKind::Exposed,
            Self::Judged => AuraKind::Judged,
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum RangeSource {
    Melee,
    #[serde(rename = "self")]
    SelfCentred,
    Hostile(i32),
    Friendly(i32),
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum ProjectileSource {
    Arrow,
    Bolt,
    Missile,
    Shadow,
    Holy,
    Nature,
    Knife,
    Flask,
    Bomb,
    Smoke,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
enum TerrainSource {
    IceWall,
    EarthPillar,
}

/// [`AbilityEffect`]'s numbers, named by kind; ticks are authored in milliseconds.
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum EffectSource {
    WeaponStrike {
        /// Weapon damage × `[numerator, denominator]`.
        multiplier: [u16; 2],
        bonus: u16,
    },
    Bash {
        stun_ms: u32,
        lockout_ms: u32,
        knockback: i32,
    },
    HealOverTime {
        percent: u16,
        duration_ms: u32,
        period_ms: u32,
    },
    Cleave {
        extra: u8,
        radius: i32,
    },
    DamageOverTime {
        base: u16,
        per_level: u16,
        duration_ms: u32,
        period_ms: u32,
    },
    Snare {
        percent: u16,
        duration_ms: u32,
    },
    Haste {
        percent: u16,
        duration_ms: u32,
    },
    Bolt {
        damage: [u16; 2],
        per_level: u16,
    },
    Nova {
        damage: [u16; 2],
        per_level: u16,
        radius: i32,
        root_ms: u32,
        unbreakable_ms: u32,
    },
    Absorb {
        base: u16,
        per_level: u16,
        duration_ms: u32,
    },
    Blizzard {
        damage: [u16; 2],
        per_level: u16,
        radius: i32,
        period_ms: u32,
    },
    Bandage {
        percent: u16,
        below_percent: u16,
    },
    Blast {
        damage: [u16; 2],
        per_level: u16,
        radius: i32,
        knockback: i32,
    },
    Charge {
        knockback: i32,
    },
    Stomp {
        damage: [u16; 2],
        per_level: u16,
        radius: i32,
        knockback: i32,
    },
    Smash {
        damage: [u16; 2],
        per_level: u16,
        range: i32,
        half_angle: u16,
        knockback: i32,
    },
    Cone {
        damage: [u16; 2],
        per_level: u16,
        range: i32,
        half_angle: u16,
        percent: u16,
        duration_ms: u32,
    },
    Beam {
        damage: [u16; 2],
        per_level: u16,
        length: i32,
        period_ms: u32,
    },
    Chain {
        damage: [u16; 2],
        per_level: u16,
        jumps: u8,
        radius: i32,
    },
    Drain {
        damage: [u16; 2],
        per_level: u16,
        period_ms: u32,
    },
    Root {
        root_ms: u32,
        unbreakable_ms: u32,
    },
    Splash {
        base: u16,
        per_level: u16,
        radius: i32,
        duration_ms: u32,
        period_ms: u32,
    },
    Smoke {
        radius: i32,
        duration_ms: u32,
    },
    Summon {
        health: u16,
        health_per_level: u16,
        damage: [u16; 2],
        damage_per_level: u16,
        swing_ms: u32,
        duration_ms: u32,
    },
    SummonTerrain {
        terrain: TerrainSource,
    },
    Leap {
        distance: i32,
        damage: [u16; 2],
        per_level: u16,
        radius: i32,
        knockback: i32,
    },
    Hook {
        damage: [u16; 2],
        per_level: u16,
    },
    Blink {
        distance: i32,
    },
    Companion {
        health: u16,
        health_per_level: u16,
        damage: [u16; 2],
        damage_per_level: u16,
        swing_ms: u32,
    },
    RaiseDead {
        health: u16,
        health_per_level: u16,
        damage: [u16; 2],
        damage_per_level: u16,
        swing_ms: u32,
        duration_ms: u32,
    },
    CorpseBurst {
        damage: [u16; 2],
        per_level: u16,
        radius: i32,
    },
    Reckoning {
        percent: u16,
        pool: u16,
    },
    Shapeshift {
        speed: u16,
        duration_ms: u32,
    },
    SignalCall,
    /// A shared status (#1771): Chilled, Exposed or Judged.
    Status {
        status: StatusSource,
        #[serde(default)]
        percent: u16,
        #[serde(default)]
        windup_percent: u16,
        duration_ms: u32,
    },
}

/// [`ticks_from_ms`] of an authored duration, refusing one it would not compile in code.
fn ticks(ms: u32) -> Result<u16, String> {
    let ticks = (u64::from(ms) * u64::from(crate::TICK_HZ) + 500) / 1_000;
    if ms > 0 && ticks == 0 {
        return Err(format!("{ms} ms is shorter than half a tick"));
    }
    if ticks > u64::from(u16::MAX) {
        return Err(format!("{ms} ms is too long"));
    }
    Ok(ticks_from_ms(ms))
}

impl EffectSource {
    fn effect(self) -> Result<AbilityEffect, String> {
        use AbilityEffect as E;
        Ok(match self {
            Self::WeaponStrike {
                multiplier: [numerator, denominator],
                bonus,
            } => {
                if denominator == 0 {
                    return Err("a weapon strike's multiplier divides by zero".into());
                }
                E::WeaponStrike {
                    numerator,
                    denominator,
                    bonus,
                }
            }
            Self::Bash {
                stun_ms,
                lockout_ms,
                knockback,
            } => E::Bash {
                stun_ticks: ticks(stun_ms)?,
                lockout_ticks: ticks(lockout_ms)?,
                knockback,
            },
            Self::HealOverTime {
                percent,
                duration_ms,
                period_ms,
            } => E::HealOverTime {
                percent,
                duration: ticks(duration_ms)?,
                period: ticks(period_ms)?,
            },
            Self::Cleave { extra, radius } => E::Cleave { extra, radius },
            Self::DamageOverTime {
                base,
                per_level,
                duration_ms,
                period_ms,
            } => E::DamageOverTime {
                base,
                per_level,
                duration: ticks(duration_ms)?,
                period: ticks(period_ms)?,
            },
            Self::Snare {
                percent,
                duration_ms,
            } => E::Snare {
                percent,
                duration: ticks(duration_ms)?,
            },
            Self::Haste {
                percent,
                duration_ms,
            } => E::Haste {
                percent,
                duration: ticks(duration_ms)?,
            },
            Self::Bolt { damage, per_level } => E::Bolt { damage, per_level },
            Self::Nova {
                damage,
                per_level,
                radius,
                root_ms,
                unbreakable_ms,
            } => E::Nova {
                damage,
                per_level,
                radius,
                root_ticks: ticks(root_ms)?,
                unbreakable_ticks: ticks(unbreakable_ms)?,
            },
            Self::Absorb {
                base,
                per_level,
                duration_ms,
            } => E::Absorb {
                base,
                per_level,
                duration: ticks(duration_ms)?,
            },
            Self::Blizzard {
                damage,
                per_level,
                radius,
                period_ms,
            } => E::Blizzard {
                damage,
                per_level,
                radius,
                period: ticks(period_ms)?,
            },
            Self::Bandage {
                percent,
                below_percent,
            } => E::Bandage {
                percent,
                below_percent,
            },
            Self::Blast {
                damage,
                per_level,
                radius,
                knockback,
            } => E::Blast {
                damage,
                per_level,
                radius,
                knockback,
            },
            Self::Charge { knockback } => E::Charge { knockback },
            Self::Stomp {
                damage,
                per_level,
                radius,
                knockback,
            } => E::Stomp {
                damage,
                per_level,
                radius,
                knockback,
            },
            Self::Smash {
                damage,
                per_level,
                range,
                half_angle,
                knockback,
            } => E::Smash {
                damage,
                per_level,
                range,
                half_angle,
                knockback,
            },
            Self::Cone {
                damage,
                per_level,
                range,
                half_angle,
                percent,
                duration_ms,
            } => E::Cone {
                damage,
                per_level,
                range,
                half_angle,
                percent,
                duration: ticks(duration_ms)?,
            },
            Self::Beam {
                damage,
                per_level,
                length,
                period_ms,
            } => E::Beam {
                damage,
                per_level,
                length,
                period: ticks(period_ms)?,
            },
            Self::Chain {
                damage,
                per_level,
                jumps,
                radius,
            } => E::Chain {
                damage,
                per_level,
                jumps,
                radius,
            },
            Self::Drain {
                damage,
                per_level,
                period_ms,
            } => E::Drain {
                damage,
                per_level,
                period: ticks(period_ms)?,
            },
            Self::Root {
                root_ms,
                unbreakable_ms,
            } => E::Root {
                root_ticks: ticks(root_ms)?,
                unbreakable_ticks: ticks(unbreakable_ms)?,
            },
            Self::Splash {
                base,
                per_level,
                radius,
                duration_ms,
                period_ms,
            } => E::Splash {
                base,
                per_level,
                radius,
                duration: ticks(duration_ms)?,
                period: ticks(period_ms)?,
            },
            Self::Smoke {
                radius,
                duration_ms,
            } => E::Smoke {
                radius,
                duration: ticks(duration_ms)?,
            },
            Self::Summon {
                health,
                health_per_level,
                damage,
                damage_per_level,
                swing_ms,
                duration_ms,
            } => E::Summon {
                health,
                health_per_level,
                damage,
                damage_per_level,
                swing_ticks: ticks(swing_ms)?,
                duration: ticks(duration_ms)?,
            },
            Self::SummonTerrain { terrain } => E::SummonTerrain {
                kind: match terrain {
                    TerrainSource::IceWall => crate::SummonedTerrainKind::IceWall,
                    TerrainSource::EarthPillar => crate::SummonedTerrainKind::EarthPillar,
                },
            },
            Self::Leap {
                distance,
                damage,
                per_level,
                radius,
                knockback,
            } => E::Leap {
                distance,
                damage,
                per_level,
                radius,
                knockback,
            },
            Self::Hook { damage, per_level } => E::Hook { damage, per_level },
            Self::Blink { distance } => E::Blink { distance },
            Self::Companion {
                health,
                health_per_level,
                damage,
                damage_per_level,
                swing_ms,
            } => E::Companion {
                health,
                health_per_level,
                damage,
                damage_per_level,
                swing_ticks: ticks(swing_ms)?,
            },
            Self::RaiseDead {
                health,
                health_per_level,
                damage,
                damage_per_level,
                swing_ms,
                duration_ms,
            } => E::RaiseDead {
                health,
                health_per_level,
                damage,
                damage_per_level,
                swing_ticks: ticks(swing_ms)?,
                duration: ticks(duration_ms)?,
            },
            Self::CorpseBurst {
                damage,
                per_level,
                radius,
            } => E::CorpseBurst {
                damage,
                per_level,
                radius,
            },
            Self::Reckoning { percent, pool } => E::Reckoning { percent, pool },
            Self::Shapeshift { speed, duration_ms } => E::Shapeshift {
                speed,
                duration: ticks(duration_ms)?,
            },
            Self::SignalCall => E::SignalCall,
            Self::Status {
                status,
                percent,
                windup_percent,
                duration_ms,
            } => {
                let kind = status.kind();
                if !matches!(
                    kind,
                    AuraKind::Chilled | AuraKind::Exposed | AuraKind::Judged
                ) {
                    return Err("a status is chilled, exposed or judged".into());
                }
                if duration_ms == 0 {
                    return Err("a status lasts".into());
                }
                E::Status {
                    kind,
                    percent,
                    windup_percent,
                    duration: ticks(duration_ms)?,
                }
            }
        })
    }
}

impl AbilitySource {
    /// The ability of `user`, refusing what does not fit it, and its combos for
    /// [`resolve_combos`].
    fn ability(self, user: AbilityUser) -> Result<(Ability, Vec<ComboSource>), String> {
        let (level, cost) = match (user, self.learn_level, self.cost) {
            (AbilityUser::Class(_), Some(level), Some(cost)) if level >= 1 => (level, cost),
            (AbilityUser::Class(_), ..) => {
                return Err("a class ability names its learn level (1 or more) and cost".into());
            }
            (AbilityUser::Creature | AbilityUser::Status, None, None) => (1, 0),
            (AbilityUser::Creature | AbilityUser::Status, ..) => {
                return Err("a creature ability or status has no learn level or cost".into());
            }
            // A fight move (#1896) is learned at no level and costs nothing by itself: the
            // fight tables name what a slot spends.
            (AbilityUser::Fight, None, None) => (1, 0),
            (AbilityUser::Fight, ..) => {
                return Err("a fight move has no learn level or cost".into());
            }
        };
        // A status is an aura a combo applies (#1771): no range, cast or combos of its own.
        let status_effect = matches!(
            self.effect,
            EffectSource::Status { .. } | EffectSource::DamageOverTime { .. }
        );
        let range = match (user, self.range) {
            (AbilityUser::Status, None)
                if status_effect
                    && self.cast_ms.is_none()
                    && self.channel_ms.is_none()
                    && self.cooldown_ms == 0
                    && self.projectile.is_none()
                    && self.combos.is_empty() =>
            {
                RangeSource::SelfCentred
            }
            (AbilityUser::Status, _) => {
                return Err(
                    "a status is a status or damage over time effect, with no range, cast, \
                     cooldown, projectile or combos"
                        .into(),
                );
            }
            (_, None) => return Err("an ability names its range".into()),
            (_, Some(_)) if matches!(self.effect, EffectSource::Status { .. }) => {
                return Err("only a status file holds a status".into());
            }
            (_, Some(range)) => range,
        };
        let cast = match (self.cast_ms, self.channel_ms) {
            (None, None) => CastTime::Instant,
            (Some(ms), None) if ms > 0 => CastTime::Cast(ticks(ms)?),
            (None, Some(ms)) if ms > 0 => CastTime::Channel(ticks(ms)?),
            _ => return Err("an ability casts or channels for a nonzero time, not both".into()),
        };
        let range = match range {
            RangeSource::Melee => AbilityRange::Melee,
            RangeSource::SelfCentred => AbilityRange::SelfCentred,
            RangeSource::Hostile(units) if units > 0 => AbilityRange::Units(units),
            RangeSource::Friendly(units) if units > 0 => AbilityRange::Friendly(units),
            RangeSource::Hostile(_) | RangeSource::Friendly(_) => {
                return Err("a reach is positive".into());
            }
        };
        let projectile = self.projectile.map(|kind| {
            use crate::ProjectileKind as P;
            match kind {
                ProjectileSource::Arrow => P::Arrow,
                ProjectileSource::Bolt => P::Bolt,
                ProjectileSource::Missile => P::Missile,
                ProjectileSource::Shadow => P::Shadow,
                ProjectileSource::Holy => P::Holy,
                ProjectileSource::Nature => P::Nature,
                ProjectileSource::Knife => P::Knife,
                ProjectileSource::Flask => P::Flask,
                ProjectileSource::Bomb => P::Bomb,
                ProjectileSource::Smoke => P::Smoke,
            }
        });
        let ability = Ability {
            id: AbilityId(self.id),
            name: Box::leak(self.name.into_boxed_str()),
            user,
            level,
            cost,
            cast,
            cooldown: ticks(self.cooldown_ms)?,
            range,
            effect: self.effect.effect()?,
            projectile,
            combos: &[],
        };
        Ok((ability, self.combos))
    }
}

/// The combos of `ability` from `sources` (#1771), naming other abilities by string ID through
/// `catalog`, refusing a payoff that cannot apply.
fn resolve_combos(
    ability: &Ability,
    sources: Vec<ComboSource>,
    catalog: &AbilityCatalog,
) -> Result<&'static [Combo], String> {
    if sources.is_empty() {
        return Ok(&[]);
    }
    // A fight move (#1896) pays off like the class ability it stands in for.
    if !matches!(ability.user, AbilityUser::Class(_) | AbilityUser::Fight) {
        return Err("only a class ability or a fight move has combos".into());
    }
    // The effects whose landing runs its combos (`synergy.rs`).
    if !matches!(
        ability.effect,
        AbilityEffect::WeaponStrike { .. }
            | AbilityEffect::Bash { .. }
            | AbilityEffect::DamageOverTime { .. }
            | AbilityEffect::Snare { .. }
            | AbilityEffect::Root { .. }
            | AbilityEffect::Bolt { .. }
            | AbilityEffect::Nova { .. }
            | AbilityEffect::Cone { .. }
            | AbilityEffect::Blast { .. }
            | AbilityEffect::Chain { .. }
            | AbilityEffect::Drain { .. }
            | AbilityEffect::Beam { .. }
            | AbilityEffect::Blizzard { .. }
            | AbilityEffect::Splash { .. }
    ) {
        return Err("this effect runs no combos".into());
    }
    let mut combos = Vec::with_capacity(sources.len());
    for source in sources {
        let named = |key: &str| {
            catalog
                .by_key(key)
                .ok_or_else(|| format!("a combo names no ability {key}"))
        };
        let condition = match &source.when {
            None => None,
            Some(WhenSource::Status(status)) => Some(ComboCondition::Kind(status.kind())),
            Some(WhenSource::Aura(key)) => {
                let aura = named(key)?;
                if aura.aura().is_none() {
                    return Err(format!("a combo looks for {key}, which leaves no aura"));
                }
                Some(ComboCondition::Own(aura.id))
            }
        };
        let apply = match &source.apply {
            None => None,
            Some(key) => {
                let status = named(key)?;
                if status.user != AbilityUser::Status {
                    return Err(format!("a combo applies {key}, which is not a status"));
                }
                Some(status.id)
            }
        };
        let own_dot = matches!(condition, Some(ComboCondition::Own(id))
            if ability_of(catalog, id).and_then(Ability::aura).is_some_and(|spec| spec.kind == AuraKind::DamageOverTime));
        if (source.consume || source.refresh) && condition.is_none() {
            return Err("a combo consumes or refreshes only what its condition found".into());
        }
        if source.detonate && !own_dot {
            return Err("a combo detonates only the caster's own damage over time".into());
        }
        if source.refresh && !matches!(condition, Some(ComboCondition::Own(_))) {
            return Err("a combo refreshes only the caster's own aura".into());
        }
        let damage_percent = source.damage_percent.unwrap_or(100);
        if damage_percent == 0 {
            return Err("a combo's damage percent is positive".into());
        }
        let cooldown_percent = source.cooldown_percent.unwrap_or(100);
        if cooldown_percent > 100 || (cooldown_percent < 100 && ability.cooldown == 0) {
            return Err("a combo shortens only a cooldown, to 0..=100 percent".into());
        }
        if source.extra_jumps > 0 && !matches!(ability.effect, AbilityEffect::Chain { .. }) {
            return Err("a combo adds jumps only to a chain".into());
        }
        combos.push(Combo {
            name: source.name.map(|name| &*Box::leak(name.into_boxed_str())),
            condition,
            damage_percent,
            cooldown_percent,
            extra_jumps: source.extra_jumps,
            refund: source.refund,
            leech_percent: source.leech_percent,
            consume: source.consume,
            detonate: source.detonate,
            refresh: source.refresh,
            apply,
        });
    }
    Ok(Box::leak(combos.into_boxed_slice()))
}

/// Row `id` of a catalogue still being built.
fn ability_of(catalog: &AbilityCatalog, id: AbilityId) -> Option<&Ability> {
    catalog
        .abilities
        .get(usize::try_from(id.get().checked_sub(1)?).ok()?)
}

/// One parsed row: its string ID, the ability without combos, and its combos' source.
type Row = (&'static str, Ability, Vec<ComboSource>);

/// The abilities of one file, each with its string ID.
fn parse_file(file: &str, text: &str, user: AbilityUser) -> Result<Vec<Row>, String> {
    let source: FileSource =
        serde_json::from_str(text).map_err(|error| format!("{file}: {error}"))?;
    if source.version != 1 {
        return Err(format!("{file}: unknown version {}", source.version));
    }
    source
        .abilities
        .0
        .into_iter()
        .map(|(key, ability)| {
            let (ability, combos) = ability
                .ability(user)
                .map_err(|error| format!("{file}: {key}: {error}"))?;
            Ok((&*Box::leak(key.into_boxed_str()), ability, combos))
        })
        .collect()
}

/// The catalogue of the class files `classes` (`[(class name, contents)]`), the creature
/// file `creatures` and the status file `statuses`.
fn parse_catalog(
    classes: &[(&str, &str)],
    creatures: &str,
    statuses: &str,
    fight: &str,
) -> Result<AbilityCatalog, String> {
    let mut rows = Vec::new();
    for &(stem, text) in classes {
        let class = PlayerClass::VARIANTS
            .iter()
            .copied()
            .find(|class| class.name() == stem)
            .ok_or_else(|| format!("{stem}.json names no class"))?;
        rows.extend(parse_file(
            &class_path(stem),
            text,
            AbilityUser::Class(class),
        )?);
    }
    rows.extend(parse_file(
        CREATURES_PATH,
        creatures,
        AbilityUser::Creature,
    )?);
    rows.extend(parse_file(STATUSES_PATH, statuses, AbilityUser::Status)?);
    rows.extend(parse_file(FIGHT_PATH, fight, AbilityUser::Fight)?);
    rows.sort_by_key(|(_, ability, _)| ability.id);
    for (index, (key, ability, _)) in rows.iter().enumerate() {
        if usize::try_from(ability.id.get()).ok() != Some(index + 1) {
            return Err(format!(
                "{key}: ability IDs run 1..={} without gaps or repeats",
                rows.len()
            ));
        }
        if rows[..index].iter().any(|(other, ..)| other == key) {
            return Err(format!("{key} names two abilities"));
        }
    }
    let mut keys = Vec::with_capacity(rows.len());
    let mut abilities = Vec::with_capacity(rows.len());
    let mut combos = Vec::with_capacity(rows.len());
    for (key, ability, sources) in rows {
        keys.push(key);
        abilities.push(ability);
        combos.push(sources);
    }
    let mut catalog = AbilityCatalog { abilities, keys };
    // Combos name other rows (#1771), so they resolve once every row is in place.
    for (index, sources) in combos.into_iter().enumerate() {
        let resolved = resolve_combos(&catalog.abilities[index], sources, &catalog)
            .map_err(|error| format!("{}: {error}", catalog.keys[index]))?;
        catalog.abilities[index].combos = resolved;
    }
    for (key, id) in HANDLES {
        if catalog.key(id) != Some(key) {
            return Err(format!("code names ability {} {key}", id.get()));
        }
    }
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_class_list_matches_the_directory() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/abilities");
        let mut listed: Vec<String> = std::fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .filter(|stem| stem != "statuses")
            .collect();
        listed.sort();
        let mut compiled: Vec<String> = CLASSES.iter().map(|(stem, _)| (*stem).into()).collect();
        compiled.sort();
        assert_eq!(listed, compiled);
        assert_eq!(CLASSES.len(), PlayerClass::VARIANTS.len());
    }

    #[test]
    fn string_ids_name_the_handles() {
        assert_eq!(
            ABILITY_CATALOG.key(ids::HEROIC_STRIKE),
            Some("heroic-strike")
        );
        assert_eq!(
            ABILITY_CATALOG
                .by_key("smoke-bomb")
                .map(|ability| ability.id),
            Some(ids::SMOKE_BOMB)
        );
        assert_eq!(ABILITY_CATALOG.key(AbilityId::new(0)), None);
        assert!(ABILITY_CATALOG.by_key("smoke bomb").is_none());
    }

    #[test]
    fn loading_refuses_malformed_abilities() {
        let refused = |class: &str, creatures: &str| {
            let mut classes = CLASSES;
            classes[0].1 = class;
            parse_catalog(&classes, creatures, STATUSES, FIGHT).expect_err("refused")
        };
        let warden = CLASSES[0].1;
        let swap = |from: &str, to: &str| {
            assert!(warden.contains(from), "{from}");
            warden.replacen(from, to, 1)
        };
        // A typo in an effect's numbers, a missing learn level, a cast and channel at once.
        let typo = swap("\"bonus\": 6", "\"bonsu\": 6");
        assert!(refused(&typo, CREATURES).contains("bonsu"));
        let unlearned = swap("\"learn_level\": 1,", "");
        assert!(refused(&unlearned, CREATURES).contains("learn level"));
        let both = swap(
            "\"cooldown_ms\": 12000",
            "\"cast_ms\": 50, \"channel_ms\": 50",
        );
        assert!(refused(&both, CREATURES).contains("not both"));
        // A repeated or skipped ID, a repeated string ID, a handle on another ability.
        assert!(refused(&swap("\"id\": 2,", "\"id\": 1,"), CREATURES).contains("without gaps"));
        assert!(refused(&swap("\"id\": 2,", "\"id\": 99,"), CREATURES).contains("without gaps"));
        let twice = swap("\"shield-bash\"", "\"heroic-strike\"");
        assert!(refused(&twice, CREATURES).contains("twice"));
        assert!(refused(&swap("\"cleave\"", "\"cleaver\""), CREATURES).contains("code names"));
        // A duration too short to be a tick.
        let blink = swap("\"stun_ms\": 2000", "\"stun_ms\": 5");
        assert!(refused(&blink, CREATURES).contains("half a tick"));
        // A creature special with a learn level.
        let from = "\"name\": \"Muck Bolt\",";
        assert!(CREATURES.contains(from));
        let creatures = CREATURES.replacen(from, "\"name\": \"Muck Bolt\", \"learn_level\": 1,", 1);
        assert!(refused(warden, &creatures).contains("no learn level"));
    }
}
