//! The fresh fighting rules as content (#1896, #1904, Atlas 5.2.i1896): `content/fight/`, tuning
//! files of the loop (#1591).
//!
//! This module is a thin shim. The `sim-fight` crate owns the files' shape
//! (`sim_fight::source`) and compiles them (`sim_fight::Rules::from_json`); here they are
//! compiled in, read through [`Sources`] so the dev loop reloads an edit, and joined to what only
//! the game knows: which class a class file belongs to, which catalogue ability a move's string
//! ID names (`content/abilities/` and `content/fight/moves.json`), and which fight weapon a
//! main-hand family stands for. Every [`FightKit`] a fighter can play by (each weapon with each
//! class that has a file, and without a class) is compiled once at load.
//!
//! A zone plays by these rules only when its content binds them
//! ([`crate::ZoneContent::with_fight_rules`]), so they are part of that content's revision.

use std::sync::LazyLock;

use sim_fight::MoveRef;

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
const MOTIONS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/fight/motions.json"
));
const MOTIONS_PATH: &str = "fight/motions.json";
/// One file per fight weapon, in name order; the stem is the weapon's name.
const WEAPONS: [(&str, &str); 7] = fight_files!(
    "weapons": "axes", "bow", "daggers", "greatsword", "staff", "sword", "wand"
);
/// One file per class with slots; the stem is [`PlayerClass::name`].
const CLASSES: [(&str, &str); 3] = fight_files!("classes": "arcanist", "ranger", "warden");

/// The class abilities a character fights with (Atlas 5.2.i1896-7).
pub const SLOTS: usize = sim_fight::SLOTS;
/// The one fight weapon carried with a shield.
const SHIELDED: &str = "sword";
/// The weapon a fighter takes when neither its main hand nor its class says.
const FALLBACK_WEAPON: &str = "sword";

/// What one fighter plays by: a fight weapon with a class's slots, or with none, and the
/// catalogue ability each of its moves names.
#[derive(Clone, Debug)]
pub struct FightKit {
    pub kit: sim_fight::Kit,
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
    /// The fight weapons by name, in name order: a weapon's index is its place here.
    weapons: Vec<&'static str>,
    /// The classes with slots, in [`CLASSES`] order.
    classes: Vec<PlayerClass>,
    /// Per weapon: the kit without a class, then one per class of `classes`.
    kits: Vec<FightKit>,
    /// A hash of the files' text.
    fingerprint: u64,
}

/// Two sets of rules are the same when they were compiled from the same files' text.
impl PartialEq for FightRules {
    fn eq(&self, other: &Self) -> bool {
        self.fingerprint == other.fingerprint
    }
}

impl Eq for FightRules {}

impl FightRules {
    /// The fight weapons' names; a weapon's index is its place here.
    #[must_use]
    pub fn weapons(&self) -> &[&'static str] {
        &self.weapons
    }

    /// The index of the fight weapon `name`.
    #[must_use]
    pub fn weapon_index(&self, name: &str) -> Option<u8> {
        self.weapons
            .iter()
            .position(|weapon| *weapon == name)
            .and_then(|index| u8::try_from(index).ok())
    }

    /// The kit of fight weapon `weapon` in the hands of `class`: with its slots when the class
    /// has a file, else without any. `None` for an index past the weapons.
    #[must_use]
    pub fn kit(&self, weapon: u8, class: Option<PlayerClass>) -> Option<&FightKit> {
        let per_weapon = 1 + self.classes.len();
        let with_class = class
            .and_then(|class| self.classes.iter().position(|other| *other == class))
            .map_or(0, |index| index + 1);
        self.kits
            .get(usize::from(weapon) * per_weapon + with_class)
            .filter(|_| usize::from(weapon) < self.weapons.len())
    }

    /// The fight weapon a fighter takes in hand unasked: its main hand's family where one
    /// stands for it, else its class's, else the sword.
    #[must_use]
    pub fn default_weapon(&self, family: WeaponFamily, class: Option<PlayerClass>) -> u8 {
        let by_family = match family {
            WeaponFamily::Sword => Some("sword"),
            WeaponFamily::Bow => Some("bow"),
            WeaponFamily::Staff => Some("staff"),
            WeaponFamily::TwoHanded => Some("greatsword"),
            WeaponFamily::Dagger => Some("daggers"),
            WeaponFamily::Unarmed | WeaponFamily::Mace | WeaponFamily::Spear => None,
        };
        let by_class = match class {
            Some(PlayerClass::Warden) => Some("sword"),
            Some(PlayerClass::Ranger) => Some("bow"),
            Some(PlayerClass::Arcanist) => Some("wand"),
            _ => None,
        };
        by_family
            .into_iter()
            .chain(by_class)
            .chain([FALLBACK_WEAPON])
            .find_map(|name| self.weapon_index(name))
            .unwrap_or(0)
    }

    /// The rules' identity for a content fingerprint.
    #[must_use]
    pub(crate) const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }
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
    ];
    files.extend(WEAPONS.iter().map(|&(stem, text)| {
        File::new(
            weapon_path(stem),
            "fight-weapon",
            text,
            shape::<sim_fight::source::Weapon>,
        )
    }));
    files.extend(CLASSES.iter().map(|&(stem, text)| {
        File::new(
            class_path(stem),
            "fight-class",
            text,
            shape::<sim_fight::source::Class>,
        )
    }));
    files
}

/// FNV-1a over `bytes`, continuing `hash`.
fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The kit of `weapon` with `class`'s slots or none, and each of its moves' catalogue ability.
fn compile_kit(
    rules: &sim_fight::Rules,
    catalog: &crate::ability::AbilityCatalog,
    weapon: &str,
    class: Option<PlayerClass>,
) -> Result<FightKit, String> {
    let shield = weapon == SHIELDED;
    let kit = match class {
        Some(class) => rules.kit(weapon, class.name(), shield)?,
        None => rules.unclassed_kit(weapon, shield)?,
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
    use strum::VariantArray;
    let catalog = crate::ability::load_catalog(sources)?;
    let tuning = sources.text(TUNING_PATH, TUNING);
    let motions = sources.text(MOTIONS_PATH, MOTIONS);
    let weapons: Vec<(&str, &str)> = WEAPONS
        .iter()
        .map(|&(stem, text)| (stem, sources.text(&weapon_path(stem), text)))
        .collect();
    let classes: Vec<(&str, &str)> = CLASSES
        .iter()
        .map(|&(stem, text)| (stem, sources.text(&class_path(stem), text)))
        .collect();
    let named = |error: String| format!("fight: {error}");
    let rules = sim_fight::Rules::from_json(tuning, motions, &weapons, &classes).map_err(named)?;
    let classed = CLASSES
        .iter()
        .map(|&(stem, _)| {
            PlayerClass::VARIANTS
                .iter()
                .copied()
                .find(|class| class.name() == stem)
                .ok_or_else(|| format!("{}: {stem} names no class", class_path(stem)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut kits = Vec::with_capacity(WEAPONS.len() * (1 + classed.len()));
    for &(weapon, _) in &WEAPONS {
        for class in core::iter::once(None).chain(classed.iter().copied().map(Some)) {
            kits.push(compile_kit(&rules, &catalog, weapon, class).map_err(named)?);
        }
    }
    let mut fingerprint = 0xcbf2_9ce4_8422_2325;
    for text in [tuning, motions].into_iter().chain(
        weapons
            .iter()
            .chain(&classes)
            .flat_map(|&(stem, text)| [stem, text]),
    ) {
        fingerprint = fnv(fingerprint, text.as_bytes());
        fingerprint = fnv(fingerprint, &[0]);
    }
    Ok(FightRules {
        tuning: rules.tuning,
        weapons: WEAPONS.iter().map(|&(stem, _)| stem).collect(),
        classes: classed,
        kits,
        fingerprint,
    })
}

/// The schemas of the fight files. Their shape is `sim-fight`'s (`sim_fight::source`), which
/// links no schema generator (it links no crate but `serde` and `libm`, #1904): the editor is
/// told only that each is a versioned object, and `check-content` and the loader say what is
/// wrong with one.
#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    let schema = |what: &str| {
        schemars::json_schema!({
            "description": format!(
                "{what} The shape is read by crates/sim-fight/src/source.rs; \
                 `cargo run -p mmorpg-core --example check-content` checks a file against it."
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn every_weapon_has_a_kit_for_every_class_and_for_none() {
        let rules = rules();
        assert_eq!(
            rules.weapons(),
            [
                "axes",
                "bow",
                "daggers",
                "greatsword",
                "staff",
                "sword",
                "wand"
            ]
        );
        for weapon in 0..7 {
            let bare = rules.kit(weapon, None).expect("a kit without a class");
            assert!(bare.kit.slots.is_empty());
            // A class without a file has no slots yet.
            let rogue = rules.kit(weapon, Some(PlayerClass::Rogue)).expect("a kit");
            assert!(rogue.kit.slots.is_empty());
            for class in [
                PlayerClass::Warden,
                PlayerClass::Ranger,
                PlayerClass::Arcanist,
            ] {
                let kit = rules.kit(weapon, Some(class)).expect("a kit");
                assert_eq!(kit.class, Some(class));
                assert_eq!(kit.kit.slots.len(), SLOTS);
                assert_eq!(kit.kit.weapon.gear.shield, kit.kit.weapon_name == "sword");
            }
        }
        assert!(rules.kit(7, None).is_none());
        let bow = rules.weapon_index("bow").unwrap();
        let ranger = rules.kit(bow, Some(PlayerClass::Ranger)).unwrap();
        assert!(ranger.ability(MoveRef::Chain(0)).is_some());
        let sword = rules.weapon_index("sword").unwrap();
        let warden = rules.kit(sword, Some(PlayerClass::Warden)).unwrap();
        assert_eq!(
            warden.ability(MoveRef::Chain(0)),
            None,
            "the blade's own blow"
        );
        assert_eq!(
            warden.ability(MoveRef::Slot {
                slot: 0,
                empowered: false
            }),
            crate::ABILITY_CATALOG
                .by_key("shield-bash")
                .map(|ability| ability.id)
        );
    }

    #[test]
    fn a_main_hand_family_or_the_class_picks_the_weapon() {
        let rules = rules();
        let name =
            |family, class| rules.weapons()[usize::from(rules.default_weapon(family, class))];
        assert_eq!(name(WeaponFamily::TwoHanded, None), "greatsword");
        assert_eq!(
            name(WeaponFamily::Dagger, Some(PlayerClass::Warden)),
            "daggers"
        );
        assert_eq!(
            name(WeaponFamily::Unarmed, Some(PlayerClass::Arcanist)),
            "wand"
        );
        assert_eq!(name(WeaponFamily::Mace, Some(PlayerClass::Ranger)), "bow");
        assert_eq!(
            name(WeaponFamily::Spear, Some(PlayerClass::Cleric)),
            "sword"
        );
    }

    #[test]
    fn loading_refuses_an_ability_no_catalogue_names() {
        let path = weapon_path("bow");
        let bow = WEAPONS[1].1;
        assert!(bow.contains("\"quick-shot\""));
        let edited: BTreeMap<String, String> =
            [(path, bow.replacen("\"quick-shot\"", "\"slow-shot\"", 1))].into();
        let error = load(Sources::overriding(&edited)).expect_err("refused");
        assert!(error.contains("names no ability"), "{error}");
    }
}
