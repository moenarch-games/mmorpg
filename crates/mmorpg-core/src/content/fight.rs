//! The fresh fighting rules as content (#1896, #1904, Atlas 5.2.i1896): `content/fight/`, tuning
//! files of the loop (#1591).
//!
//! This module is a thin shim. The `sim-fight` crate owns the files' shape
//! (`sim_fight::source`) and compiles them (`sim_fight::Rules::from_json`); here they are
//! compiled in, read through [`Sources`] so the dev loop reloads an edit, and joined to what only
//! the game knows: which class a class file belongs to and which catalogue ability a move's
//! string ID names (`content/abilities/` and `content/fight/moves.json`). Every [`FightKit`] a
//! fighter can play by (each weapon, with a shield where it takes one, with every class and without a class, and the inactive kit for unsupported items) is compiled once at load.
//!
//! Which fight weapon a fighter holds is the equipped items' alone (#1908): an item names its
//! [`FightWeapon`] in the item data, and [`FightArms`] is what a fighter's two hands give.
//!
//! A zone plays by these rules only when its content binds them
//! ([`crate::ZoneContent::with_fight_rules`]), so they are part of that content's revision.

use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};

use sim_fight::{MoveRef, Weight};
use strum::VariantArray;

use crate::content::sources::{self, File, Sources, shape};
use crate::rng::{FNV1A, fnv1a};
use crate::{AbilityId, PlayerClass};

crate::content_file!(TUNING_PATH, TUNING = "fight/tuning.json");
crate::content_file!(MOTIONS_PATH, MOTIONS = "fight/motions.json");
crate::content_file!(FOES_PATH, FOES = "fight/foes.json");
/// One file per fight weapon, in name order; the stem is the weapon's name.
const WEAPONS: [(&str, &str); 13] = crate::content_files!(
    "fight/weapons": "axes", "bow", "dagger", "daggers", "fists", "greataxe", "greatsword", "mace", "maul", "spear", "staff", "sword", "wand"
);
/// One file per class with slots; the stem is [`PlayerClass::name`].
const CLASSES: [(&str, &str); 7] = crate::content_files!(
    "fight/classes": "arcanist", "cleric", "druid", "necromancer", "ranger", "rogue", "warden"
);

/// The class abilities a character fights with (Atlas 5.2.i1896-7).
pub const SLOTS: usize = sim_fight::SLOTS;

/// A fight weapon: one of the weapon files under `content/fight/weapons/`, by its place among
/// them in name order. An item names the one it is in the item data (#1908).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FightWeapon(u8);

impl FightWeapon {
    /// The fight weapon whose file is `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        WEAPONS
            .iter()
            .position(|&(stem, _)| stem == name)
            .and_then(|index| u8::try_from(index).ok())
            .map(Self)
    }

    /// The fight weapon at `index` among the files in name order.
    #[must_use]
    pub const fn from_index(index: u8) -> Option<Self> {
        if (index as usize) < WEAPONS.len() {
            Some(Self(index))
        } else {
            None
        }
    }

    /// Its place among the files in name order.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }

    /// Its file's name: `sword`, `bow`, …
    #[must_use]
    pub const fn name(self) -> &'static str {
        WEAPONS[self.0 as usize].0
    }

    /// Every fight weapon, in name order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..WEAPONS.len()).filter_map(|index| u8::try_from(index).ok().map(Self))
    }
}

/// What a fighter's hands hold for the fight (#1908): the fight weapon its main-hand item
/// names, fists for an empty main hand, none for an unsupported item, and whether a shield is
/// carried beside it. Only the equipped items say ([`FightRules::arms`]).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct FightArms {
    pub weapon: Option<FightWeapon>,
    /// A shield on the off arm: only beside a weapon that takes one.
    pub shield: bool,
}

/// What one fighter plays by: a fight weapon, with a shield or not, with a class's slots or
/// with none, and the catalogue ability each of its moves names; or an unsupported item, with a
/// body and no move.
#[derive(Clone, Debug)]
pub struct FightKit {
    pub kit: sim_fight::Kit,
    /// What the hands hold.
    pub arms: FightArms,
    /// The class whose slots it carries.
    pub class: Option<PlayerClass>,
    abilities: Vec<(MoveRef, AbilityId)>,
}

impl FightKit {
    /// The catalogue ability the move `named` looses or lands with; `None` for a weapon's own
    /// blow.
    #[must_use]
    pub fn ability(&self, named: MoveRef) -> Option<AbilityId> {
        self.abilities
            .iter()
            .find(|&&(other, _)| other == named)
            .map(|&(_, ability)| ability)
    }
}

/// The fresh fighting rules a zone plays by.
#[derive(Clone, Debug)]
pub struct FightRules {
    /// The tuning every kit shares.
    pub tuning: sim_fight::rules::Tuning,
    /// Per fight weapon, in [`FightWeapon`] order.
    weapons: Vec<WeaponKits>,
    pub(crate) fists: FightWeapon,
    /// A held item whose moves are unavailable.
    unsupported: FightKit,
    /// The creatures that fight on a skeleton (#1916), by the name a creature template gives.
    foes: sim_fight::Foes,
    /// How heavy a hit by each ability a move looses is to a heavy foe (#2115): as the heaviest
    /// move that names it.
    weights: BTreeMap<AbilityId, Weight>,
    /// A hash of the files' text.
    fingerprint: u64,
}

/// One fight weapon's kits: the kit without a class, then one per class with slots.
#[derive(Clone, Debug)]
struct WeaponKits {
    alone: Vec<FightKit>,
    /// The same with a shield on the off arm; empty for a weapon that takes none.
    shielded: Vec<FightKit>,
}

/// Two sets of rules are the same when they were compiled from the same files' text.
impl PartialEq for FightRules {
    fn eq(&self, other: &Self) -> bool {
        self.fingerprint == other.fingerprint
    }
}

impl Eq for FightRules {}

impl FightRules {
    /// What two hands hold for the fight: the fight weapon the main-hand item names (none for
    /// an item without moves), and a shield only when one is worn beside a
    /// weapon that takes one, a striking weapon held in one hand.
    #[must_use]
    pub fn arms(&self, weapon: Option<FightWeapon>, shield_worn: bool) -> FightArms {
        FightArms {
            weapon,
            shield: shield_worn && weapon.is_some_and(|weapon| self.takes_shield(weapon)),
        }
    }

    /// Whether a shield may be carried beside `weapon`.
    #[must_use]
    pub fn takes_shield(&self, weapon: FightWeapon) -> bool {
        !self.weapons[usize::from(weapon.index())]
            .shielded
            .is_empty()
    }

    /// The kit of `arms` in the hands of `class`: the weapon's moves with the class's slots
    /// for a classed fighter; for hands without a fight weapon, the kit
    /// for unsupported items. Fists use only their own moves.
    #[must_use]
    pub fn kit(&self, arms: FightArms, class: Option<PlayerClass>) -> &FightKit {
        let Some(weapon) = arms.weapon else {
            return &self.unsupported;
        };
        let kits = &self.weapons[usize::from(weapon.index())];
        if weapon == self.fists {
            return &kits.alone[0];
        }
        let with_class = class.map_or(0, |class| usize::from(class.code()) + 1);
        if arms.shield && !kits.shielded.is_empty() {
            &kits.shielded[with_class]
        } else {
            &kits.alone[with_class]
        }
    }

    // A cooldown or aura can outlive the weapon that started it. Restore
    // against all kits the class can equip, including shield variants.
    fn class_kits(&self, class: PlayerClass) -> impl Iterator<Item = &FightKit> {
        self.weapons
            .iter()
            .flat_map(|weapon| weapon.alone.iter().chain(&weapon.shielded))
            .filter(move |kit| kit.class == Some(class))
    }

    pub(crate) fn permits_cooldown(&self, class: PlayerClass, cooldown: &crate::Cooldown) -> bool {
        self.class_kits(class).any(|kit| {
            kit.kit.slots.iter().enumerate().any(|(index, slot)| {
                let Ok(slot_id) = u8::try_from(index) else {
                    return false;
                };
                u32::from(cooldown.remaining) <= cooldown_ticks(slot.cooldown_ms)
                    && kit.ability(MoveRef::Slot {
                        slot: slot_id,
                        empowered: false,
                    }) == Some(cooldown.ability)
            })
        })
    }

    pub(crate) fn permits_aura(&self, class: PlayerClass, id: AbilityId) -> bool {
        self.class_kits(class).any(|kit| {
            kit.abilities.iter().any(|&(_, source)| {
                source == id
                    || crate::ability_by_id(source).is_some_and(|ability| {
                        ability.combos.iter().any(|combo| combo.apply == Some(id))
                    })
            })
        })
    }

    /// How heavy a hit by `ability` is to a heavy foe (#2115): as the heaviest move that looses it
    /// ([`MoveRef::weight`]), and full for one no move names.
    pub(crate) fn weight(&self, ability: AbilityId) -> Weight {
        self.weights.get(&ability).copied().unwrap_or(Weight::Full)
    }

    /// The foe a creature template names (#1916): its body, attacks and what the zone's AI
    /// reads of it.
    #[must_use]
    pub fn foe(&self, name: &str) -> Option<&sim_fight::FoeKind> {
        self.foes.get(name)
    }

    /// Every foe's name, in name order.
    pub fn foe_names(&self) -> impl Iterator<Item = &str> {
        self.foes.names()
    }

    /// The rules' identity for a content fingerprint.
    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }
}

/// The files the loader reads (#1591), in the order it reads them.
pub(crate) fn files() -> Vec<File> {
    let mut files = vec![
        File::new(
            TUNING_PATH,
            "fight-tuning",
            TUNING,
            shape::<sim_fight::source::Tuning>,
        ),
        File::new(
            MOTIONS_PATH,
            "fight-motions",
            MOTIONS,
            shape::<sim_fight::source::Motions>,
        ),
        File::new(
            FOES_PATH,
            "fight-foes",
            FOES,
            shape::<sim_fight::source::Foes>,
        ),
    ];
    files.extend(File::dir(
        "fight/weapons",
        "fight-weapon",
        &WEAPONS,
        shape::<sim_fight::source::Weapon>,
    ));
    files.extend(File::dir(
        "fight/classes",
        "fight-class",
        &CLASSES,
        shape::<sim_fight::source::Class>,
    ));
    files
}

/// `unclassed`, the kit of `arms` with a shield or not, with `class`'s slots or none, and each of
/// its moves' catalogue ability.
fn compile_kit(
    rules: &sim_fight::Rules,
    catalog: &crate::ability::AbilityCatalog,
    arms: FightWeapon,
    unclassed: &sim_fight::Kit,
    class: Option<PlayerClass>,
) -> Result<FightKit, String> {
    let weapon = arms.name();
    let kit = match class {
        Some(class) => rules.class_kit(unclassed, class.name())?,
        None => unclassed.clone(),
    };
    let who = class.map_or("no class", PlayerClass::name);
    let mut abilities = Vec::new();
    for (named, one) in kit.moves() {
        let Some(key) = one.ability.as_deref() else {
            continue;
        };
        let ability = catalog
            .by_key(key)
            .ok_or_else(|| format!("{weapon} with {who}: {key:?} names no ability"))?;
        abilities.push((named, ability.id));
    }
    for (index, slot) in kit.slots.iter().enumerate() {
        if slot.cost > 100 {
            return Err(format!(
                "{weapon} with {who}, slot {index}: a cost is at most the whole bar"
            ));
        }
        // A projection measures a cooldown against its ability's own in the catalogue.
        let own = slot
            .plain
            .ability
            .as_deref()
            .and_then(|key| catalog.by_key(key))
            .map_or(0, |ability| u32::from(ability.cooldown));
        if cooldown_ticks(slot.cooldown_ms) > own {
            return Err(format!(
                "{weapon} with {who}, slot {index}: a slot cools down no longer than its \
                 ability does in the catalogue"
            ));
        }
    }
    Ok(FightKit {
        kit,
        arms: FightArms {
            weapon: Some(arms),
            shield: unclassed.weapon.gear.shield,
        },
        class,
        abilities,
    })
}

/// A slot's cooldown in ticks, rounded to the nearest.
#[must_use]
pub(crate) const fn cooldown_ticks(ms: u32) -> u32 {
    (ms.saturating_mul(crate::TICK_HZ as u32) + 500) / 1_000
}

/// The fresh fighting rules of `sources`, over the ability catalogue of the same sources.
pub(crate) fn load(sources: Sources) -> Result<FightRules, String> {
    let catalog = crate::ability::load_catalog(sources)?;
    let tuning = sources.text(TUNING_PATH, TUNING);
    let motions = sources.text(MOTIONS_PATH, MOTIONS);
    let weapons = sources.dir("fight/weapons", &WEAPONS);
    let classes = sources.dir("fight/classes", &CLASSES);
    let named = |error: String| format!("fight: {error}");
    let rules = sim_fight::Rules::from_json(tuning, motions, &weapons, &classes).map_err(named)?;
    let foes_text = sources.text(FOES_PATH, FOES);
    let foes = sim_fight::Foes::from_json(&rules, foes_text).map_err(named)?;
    // Kits are indexed directly by the stable class code after the unclassed kit.
    let mut classed = PlayerClass::VARIANTS.to_vec();
    classed.sort_by_key(|class| class.code());
    for (index, class) in classed.iter().enumerate() {
        if usize::from(class.code()) != index
            || !classes.iter().any(|&(stem, _)| stem == class.name())
        {
            return Err(format!(
                "missing fight kit for class {index} ({})",
                class.name()
            ));
        }
    }
    let fists = FightWeapon::named("fists").ok_or("missing fist moves")?;
    let mut kits = Vec::with_capacity(WEAPONS.len());
    for weapon in FightWeapon::all() {
        let per_class = |shield: bool| {
            let unclassed = rules.unclassed_kit(weapon.name(), shield).map_err(named)?;
            core::iter::once(None)
                .chain(
                    classed
                        .iter()
                        .copied()
                        .filter(|_| weapon != fists)
                        .map(Some),
                )
                .map(|class| compile_kit(&rules, &catalog, weapon, &unclassed, class))
                .collect::<Result<Vec<_>, _>>()
                .map_err(named)
        };
        let alone = per_class(false)?;
        let shielded = if alone[0].kit.weapon.takes_shield() {
            per_class(true)?
        } else {
            Vec::new()
        };
        kits.push(WeaponKits { alone, shielded });
    }
    let mut weights = BTreeMap::new();
    for kit in kits
        .iter()
        .flat_map(|one| one.alone.iter().chain(&one.shielded))
    {
        for &(named, ability) in &kit.abilities {
            let weight = weights.entry(ability).or_insert(Weight::Light);
            *weight = named.weight().max(*weight);
        }
    }
    let mut fingerprint = FNV1A;
    for text in [tuning, motions, foes_text].into_iter().chain(
        weapons
            .iter()
            .chain(&classes)
            .flat_map(|&(stem, text)| [stem, text]),
    ) {
        fingerprint = fnv1a(fingerprint, text.as_bytes());
        fingerprint = fnv1a(fingerprint, &[0]);
    }
    Ok(FightRules {
        tuning: rules.tuning,
        weapons: kits,
        fists,
        unsupported: FightKit {
            kit: rules.unarmed_kit(),
            arms: FightArms::default(),
            class: None,
            abilities: Vec::new(),
        },
        foes,
        weights,
        fingerprint,
    })
}

/// The schemas of the fight files. Their shape is `sim-fight`'s (`sim_fight::source`), which
/// links no schema generator (it links no crate but `serde` and `libm`, #1904): the editor is
/// told only that each is a versioned object, and `check-content` and the loader say what is
/// wrong with one.
#[cfg(feature = "schemas")]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    let schema = |what: &str| {
        schemars::json_schema!({
            "description": format!(
                "{what} The shape is read by crates/sim-fight/src/source.rs; \
                 `cargo run -p mmorpg-greyhaven --example check-content` checks a file against it."
            ),
            "type": "object",
            "required": ["version"],
            "properties": { "version": { "const": 1 } }
        })
    };
    vec![
        (
            "fight-tuning",
            schema("The fresh fighting rules' tuning (content/fight/README.md)."),
        ),
        (
            "fight-motions",
            schema("The fighters' stances and motions (content/fight/README.md)."),
        ),
        (
            "fight-foes",
            schema("The creatures that fight on a skeleton (content/fight/README.md)."),
        ),
        (
            "fight-weapon",
            schema("One fight weapon: its gear and moves (content/fight/README.md)."),
        ),
        (
            "fight-class",
            schema("One class's four ability slots (content/fight/README.md)."),
        ),
    ]
}

static RULES: LazyLock<FightRules> =
    LazyLock::new(|| load(sources::active()).expect("committed fight rules are valid"));

/// The fresh fighting rules of the tuning files: what a zone binds to play by them.
#[must_use]
pub fn rules() -> &'static FightRules {
    &RULES
}

/// The rules a world plays by: the sword chain and the wolf bodies from their sampled takes.
pub fn authored_rules() -> &'static FightRules {
    static AUTHORED: LazyLock<FightRules> = LazyLock::new(|| sampled(rules().clone(), true));
    &AUTHORED
}

/// `compiled` with the wolves' sampled bodies and, when `sword`, the sampled sword chain.
fn sampled(mut compiled: FightRules, sword: bool) -> FightRules {
    if sword {
        for weapon in &mut compiled.weapons {
            for kit in weapon.alone.iter_mut().chain(&mut weapon.shielded) {
                sim_fight::clip::equip_sword(&mut kit.kit);
            }
        }
        compiled.fingerprint = fnv1a(compiled.fingerprint, sim_fight::clip::SWORD);
    }
    compiled.foes.sample_wolves();
    compiled.fingerprint = fnv1a(compiled.fingerprint, sim_fight::wolf::SAMPLES);
    compiled
}

/// Every rule file, its path under `content/` and its text as the rules read it now: what an
/// experiment ([`experiment`]) edits.
#[must_use]
pub fn rule_files() -> BTreeMap<String, String> {
    let sources = sources::active();
    let single = [
        (TUNING_PATH, TUNING),
        (MOTIONS_PATH, MOTIONS),
        (FOES_PATH, FOES),
    ]
    .map(|(path, text)| (path.to_owned(), sources.text(path, text).to_owned()));
    let dirs = [
        ("fight/weapons", &WEAPONS[..]),
        ("fight/classes", &CLASSES[..]),
    ];
    let listed = dirs.into_iter().flat_map(|(dir, files)| {
        let texts = sources.dir(dir, files).into_iter();
        texts.map(move |(stem, text)| (format!("{dir}/{stem}.json"), text.to_owned()))
    });
    single.into_iter().chain(listed).collect()
}

/// The rules of `files` (all of [`rule_files`], some of them edited), checked by the loader a
/// build uses. `sampled_sword` plays the sword chain by its sampled take, which carries its own
/// timing: an experiment that edits that timing plays the posed motions instead.
///
/// One set of rules is kept for each distinct experiment, for as long as the process runs: a zone
/// holds its rules for its whole life. Only a tool runs experiments.
///
/// # Errors
/// What the loader refuses.
pub fn experiment(
    files: &BTreeMap<String, String>,
    sampled_sword: bool,
) -> Result<&'static FightRules, String> {
    static KEPT: Mutex<BTreeMap<u64, &'static FightRules>> = Mutex::new(BTreeMap::new());
    let compiled = sampled(load(Sources::overriding(files))?, sampled_sword);
    let mut kept = KEPT.lock().map_err(|_| "an experiment failed before")?;
    Ok(kept
        .entry(compiled.fingerprint)
        .or_insert_with(|| Box::leak(Box::new(compiled))))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn every_weapon_has_a_kit_for_every_class_and_for_none() {
        let rules = rules();
        let names: Vec<_> = FightWeapon::all().map(FightWeapon::name).collect();
        assert_eq!(
            names,
            [
                "axes",
                "bow",
                "dagger",
                "daggers",
                "fists",
                "greataxe",
                "greatsword",
                "mace",
                "maul",
                "spear",
                "staff",
                "sword",
                "wand"
            ]
        );
        assert_eq!(FightWeapon::named("club"), None);
        for weapon in FightWeapon::all() {
            assert_eq!(FightWeapon::named(weapon.name()), Some(weapon));
            // A shield is carried only beside a striking weapon held in one hand.
            let takes = ["dagger", "mace", "sword"].contains(&weapon.name());
            assert_eq!(rules.takes_shield(weapon), takes, "{}", weapon.name());
            for shield in [false, true] {
                let arms = rules.arms(Some(weapon), shield);
                assert_eq!(arms.shield, shield && takes);
                let bare = rules.kit(arms, None);
                assert!(bare.kit.slots.is_empty());
                use strum::VariantArray;
                for &class in PlayerClass::VARIANTS {
                    let kit = rules.kit(arms, Some(class));
                    if weapon == rules.fists {
                        assert!(std::ptr::eq(kit, bare));
                        continue;
                    }
                    assert_eq!((kit.arms, kit.class), (arms, Some(class)));
                    assert_eq!(kit.kit.weapon_name, weapon.name());
                    assert_eq!(kit.kit.slots.len(), SLOTS);
                    assert_eq!(kit.kit.weapon.gear.shield, arms.shield);
                }
            }
        }
        let arms = |name: &str, shield| rules.arms(FightWeapon::named(name), shield);
        let ranger = rules.kit(arms("bow", false), Some(PlayerClass::Ranger));
        assert!(ranger.ability(MoveRef::Chain(0)).is_some());
        let first_slot = |name: &str, shield| {
            rules
                .kit(arms(name, shield), Some(PlayerClass::Warden))
                .ability(MoveRef::Slot {
                    slot: 0,
                    empowered: false,
                })
        };
        let ability = |key: &str| crate::ABILITY_CATALOG.by_key(key).map(|ability| ability.id);
        let warden = rules.kit(arms("sword", true), Some(PlayerClass::Warden));
        assert_eq!(
            warden.ability(MoveRef::Chain(0)),
            None,
            "the blade's own blow"
        );
        // With a shield the class's bash stays; without one the weapon bashes with its own.
        for (weapon, own) in [
            ("sword", "pommel-strike"),
            ("mace", "ram"),
            ("dagger", "gouge"),
        ] {
            assert_eq!(first_slot(weapon, true), ability("shield-bash"), "{weapon}");
            assert_eq!(first_slot(weapon, false), ability(own), "{weapon}");
        }
    }

    /// Hands without a fight weapon play the inactive kit for unsupported items, whatever the class: a body
    /// and no move (#1908).
    #[test]
    fn hands_without_a_fight_weapon_have_no_move() {
        let rules = rules();
        for (shield, class) in [(false, None), (true, Some(PlayerClass::Warden))] {
            let arms = rules.arms(None, shield);
            assert_eq!(arms, FightArms::default());
            let kit = rules.kit(arms, class);
            assert_eq!((kit.arms, kit.class), (FightArms::default(), None));
            assert_eq!(kit.kit.moves().count(), 0);
            assert!(!kit.kit.weapon.gear.shield);
        }
    }

    #[test]
    fn loading_refuses_an_ability_no_catalogue_names() {
        let path = "fight/weapons/bow.json".to_owned();
        let bow = WEAPONS[1].1;
        assert!(bow.contains("\"quick-shot\""));
        let edited: BTreeMap<String, String> =
            [(path, bow.replacen("\"quick-shot\"", "\"slow-shot\"", 1))].into();
        let error = load(Sources::overriding(&edited)).expect_err("refused");
        assert!(error.contains("names no ability"), "{error}");
    }
}
