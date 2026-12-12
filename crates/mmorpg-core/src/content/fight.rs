//! The fresh fighting rules as content (#1896, Atlas 5.2.i1896): `content/fight/`, tuning files
//! of the loop (#1591).
//!
//! - `tuning.json`: the aim help's cones and range, what a basic hit gives the class bar, the
//!   opening a finisher or charged hit leaves, and the ranged chain's window.
//! - `weapons/<family>.json`: what a weapon family adds to its basic strikes: a ranged family's
//!   chain, its moves while running forward, backing off or in the air, and every family's
//!   charged move by how long it was held.
//! - `classes/<class>.json`: a class's four ability slots, each with its cost, cooldown, aim
//!   help and the stronger version an opening turns it into.
//!
//! Every move and slot names a catalog ability by string ID (`content/abilities/` and
//! `content/fight/moves.json`); what an effect kind does stays code. A zone plays by these rules
//! only when its content binds them ([`crate::ZoneContent::with_fight_rules`]), so they are
//! part of that content's revision.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::content::sources::{self, File, Sources, shape};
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
/// One file per weapon family the rules add moves to; the stem is the family's name in lower
/// case.
const WEAPONS: [(&str, &str); 3] = fight_files!("weapons": "sword", "bow", "staff");
/// One file per class with a kit; the stem is [`PlayerClass::name`].
const CLASSES: [(&str, &str); 3] = fight_files!("classes": "warden", "ranger", "arcanist");

/// A full turn in yaw units.
const TURN: u32 = 65_536;
/// The class abilities a character fights with (Atlas 5.2.i1896-7).
pub const SLOTS: usize = 4;
/// The widest aim help, in degrees.
const MAX_AIM_DEGREES: u32 = 45;
/// The longest any timing of these files runs, in milliseconds.
const MAX_MS: u32 = 60_000;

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

/// One weapon move: a catalog ability loosed `shots` times.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Move {
    pub ability: AbilityId,
    pub aim: AimHelp,
    /// How many times the ability is loosed at once, fanned `spread` yaw units apart.
    pub shots: u8,
    pub spread: u16,
    /// Ticks until the next basic move may begin.
    pub recovery: u16,
    /// Whether a hit of it opens the window that empowers the next class ability.
    pub opens: bool,
}

/// A ranged family's basic moves, picked like a basic strike: the chain standing, and its own
/// move while running forward, backing off or in the air (the chain's next move without one).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RangedMoves {
    pub chain: [Move; 3],
    pub running: Option<Move>,
    pub backing: Option<Move>,
    pub airborne: Option<Move>,
}

/// What the rules add to one weapon family's basic strikes.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct WeaponRules {
    pub family: WeaponFamily,
    /// A ranged family's basic moves; a melee family keeps its strikes.
    pub ranged: Option<RangedMoves>,
    /// The charged move by how many ticks the input was held, shortest hold first: a release
    /// strikes with the last tier it reached, and before the first with nothing.
    pub charged: Vec<(u16, Move)>,
}

/// One class ability slot.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Slot {
    pub ability: AbilityId,
    /// What an opening turns it into.
    pub empowered: Option<AbilityId>,
    /// Class bar spent.
    pub cost: u16,
    pub cooldown: u16,
    pub aim: AimHelp,
    /// Whether it is placed on the ground where the reticle points.
    pub placed: bool,
}

/// A class's kit.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ClassRules {
    pub class: PlayerClass,
    pub slots: [Slot; SLOTS],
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
    /// Ticks after a ranged chain move's recovery in which the next press continues the chain.
    pub chain_window: u16,
    /// Ticks after a class ability or charged move until the next move of any kind.
    pub ability_recovery: u16,
    weapons: Vec<WeaponRules>,
    classes: Vec<ClassRules>,
}

impl FightRules {
    /// What the rules add to `family`'s strikes, if anything.
    #[must_use]
    pub fn weapon(&self, family: WeaponFamily) -> Option<&WeaponRules> {
        self.weapons.iter().find(|weapon| weapon.family == family)
    }

    /// The kit of `class`, if it has one yet.
    #[must_use]
    pub fn class(&self, class: PlayerClass) -> Option<&ClassRules> {
        self.classes.iter().find(|kit| kit.class == class)
    }

    /// The weapon move that looses `ability`, in any family: a basic or charged move's hit fills
    /// the class bar, and one that `opens` leaves an opening.
    #[must_use]
    pub fn weapon_move(&self, ability: AbilityId) -> Option<Move> {
        self.weapons.iter().find_map(|weapon| {
            let ranged = weapon.ranged.iter().flat_map(|ranged| {
                ranged
                    .chain
                    .into_iter()
                    .chain(ranged.running)
                    .chain(ranged.backing)
                    .chain(ranged.airborne)
            });
            ranged
                .chain(weapon.charged.iter().map(|&(_, charged)| charged))
                .find(|candidate| candidate.ability == ability)
        })
    }

    /// The rules as words for a content fingerprint, in a fixed order.
    #[must_use]
    pub(crate) fn words(&self) -> Vec<u64> {
        fn of_move(words: &mut Vec<u64>, one: Move) {
            words.extend([
                u64::from(one.ability.get()),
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
            u64::from(self.ability_recovery),
            self.weapons.len() as u64,
        ];
        for weapon in &self.weapons {
            words.push(u64::from(weapon.family.code()));
            words.push(u64::from(weapon.ranged.is_some()));
            if let Some(ranged) = weapon.ranged {
                for one in ranged.chain {
                    of_move(&mut words, one);
                }
                for one in [ranged.running, ranged.backing, ranged.airborne] {
                    words.push(u64::from(one.is_some()));
                    if let Some(one) = one {
                        of_move(&mut words, one);
                    }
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
                    u64::from(slot.cost),
                    u64::from(slot.cooldown),
                    slot.aim as u64,
                    u64::from(slot.placed),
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
    ability: AbilityRecoverySource,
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

/// How long a class ability or charged move holds the next move back.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct AbilityRecoverySource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    recovery_ms: u32,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct WeaponSource {
    version: u32,
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// The basic chain of a ranged family, three moves; a melee family names none and keeps its
    /// strikes.
    #[serde(default)]
    chain: Option<[MoveSource; 3]>,
    /// The basic move while running forward, backing off and in the air (ranged families).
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

/// One move: the catalog ability by string ID and how it is loosed.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct MoveSource {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    ability: String,
    #[serde(default)]
    aim: AimHelp,
    /// Loosed this many times at once (1–7), `spread_degrees` apart.
    #[serde(default = "one")]
    shots: u8,
    #[serde(default)]
    spread_degrees: u32,
    /// Until the next basic move may begin (50–5000 ms).
    recovery_ms: u32,
    #[serde(default)]
    opens: bool,
    /// A charge tier alone: the release strikes with this move once the input was held this
    /// long (50–5000 ms).
    #[serde(default)]
    hold_ms: Option<u32>,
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
    /// Class bar spent, in percent of the bar (0–100).
    cost_percent: u16,
    #[serde(default)]
    cooldown_ms: u32,
    #[serde(default)]
    aim: AimHelp,
    /// Placed on the ground where the reticle points.
    #[serde(default)]
    placed: bool,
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

fn weapon_move(
    catalog: &crate::ability::AbilityCatalog,
    source: MoveSource,
) -> Result<Move, String> {
    if source.hold_ms.is_some() {
        return Err(format!(
            "{}: only a charge tier names a hold",
            source.ability
        ));
    }
    if !(1..=7).contains(&source.shots) {
        return Err(format!("{}: shots are 1–7", source.ability));
    }
    Ok(Move {
        ability: ability(catalog, &source.ability)?,
        aim: source.aim,
        shots: source.shots,
        spread: yaw(source.spread_degrees, "spread_degrees")?,
        recovery: ticks(source.recovery_ms, [50, 5_000], "recovery_ms")?,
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
    stem: &str,
    text: &str,
) -> Result<WeaponRules, String> {
    let source: WeaponSource = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let family = WeaponFamily::ALL
        .into_iter()
        .find(|family| family.name().eq_ignore_ascii_case(stem))
        .ok_or_else(|| format!("{stem} names no weapon family"))?;
    let one = |source: Option<MoveSource>| source.map(|one| weapon_move(catalog, one)).transpose();
    let ranged = match source.chain {
        Some([first, second, finisher]) => Some(RangedMoves {
            chain: [
                weapon_move(catalog, first)?,
                weapon_move(catalog, second)?,
                weapon_move(catalog, finisher)?,
            ],
            running: one(source.running)?,
            backing: one(source.backing)?,
            airborne: one(source.airborne)?,
        }),
        None if source.running.is_some()
            || source.backing.is_some()
            || source.airborne.is_some() =>
        {
            return Err("only a family with a chain names moves by movement".into());
        }
        None => None,
    };
    let mut charged = Vec::with_capacity(source.charged.len());
    for mut tier in source.charged {
        let hold = tier
            .hold_ms
            .take()
            .ok_or_else(|| format!("{}: a charge tier names its hold", tier.ability))?;
        let hold = ticks(hold, [50, 5_000], "hold_ms")?;
        if charged.last().is_some_and(|&(earlier, _)| earlier >= hold) {
            return Err("charge tiers hold longer and longer".into());
        }
        charged.push((hold, weapon_move(catalog, tier)?));
    }
    Ok(WeaponRules {
        family,
        ranged,
        charged,
    })
}

fn parse_class(
    catalog: &crate::ability::AbilityCatalog,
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
        slots.push(Slot {
            ability: ability(catalog, &slot.ability)?,
            empowered: slot
                .empowered
                .as_deref()
                .map(|key| ability(catalog, key))
                .transpose()?,
            cost: slot.cost_percent,
            cooldown,
            aim: slot.aim,
            placed: slot.placed,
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
    let mut files = vec![File::new(
        TUNING_PATH,
        "fight-tuning",
        TUNING,
        shape::<TuningSource>,
    )];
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
    let weapons = WEAPONS
        .iter()
        .map(|&(stem, text)| {
            let path = weapon_path(stem);
            parse_weapon(&catalog, stem, sources.text(&path, text))
                .map_err(|error| format!("{path}: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let classes = CLASSES
        .iter()
        .map(|&(stem, text)| {
            let path = class_path(stem);
            parse_class(&catalog, stem, sources.text(&path, text))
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
        ability_recovery: ticks(
            tuning.ability.recovery_ms,
            [50, 2_000],
            "ability.recovery_ms",
        )
        .map_err(named)?,
        weapons,
        classes,
    })
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![
        ("fight-tuning", schemars::schema_for!(TuningSource)),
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
        let ranged = bow.ranged.expect("the bow is ranged");
        assert!(
            ranged.chain[2].opens,
            "the chain's last move is its finisher"
        );
        assert!(!ranged.chain[0].opens);
        assert!(
            rules
                .weapon(WeaponFamily::Sword)
                .expect("sword")
                .ranged
                .is_none()
        );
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
        assert_eq!(
            rules.weapon_move(ranged.chain[0].ability),
            Some(ranged.chain[0])
        );
    }

    #[test]
    fn loading_refuses_what_the_tables_get_wrong() {
        let catalog: &crate::ability::AbilityCatalog = &crate::ABILITY_CATALOG;
        let bow = WEAPONS[1].1;
        let swap = |text: &str, from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            text.replacen(from, to, 1)
        };
        let unknown = swap(bow, "\"quick-shot\"", "\"slow-shot\"");
        assert!(
            parse_weapon(catalog, "bow", &unknown)
                .expect_err("refused")
                .contains("names no ability")
        );
        assert!(
            parse_weapon(catalog, "club", bow)
                .expect_err("refused")
                .contains("no weapon family")
        );
        let warden = CLASSES[0].1;
        let costly = swap(warden, "\"cost_percent\": 25", "\"cost_percent\": 250");
        assert!(
            parse_class(catalog, "warden", &costly)
                .expect_err("refused")
                .contains("whole bar")
        );
    }
}
