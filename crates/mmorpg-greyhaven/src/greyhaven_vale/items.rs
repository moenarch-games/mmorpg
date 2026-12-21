//! Greyhaven's item catalog (#1595), authored as data: `content/greyhaven/items/<category>.json`,
//! one file per [`ItemCategory`], each item defined once, by name, with its stable ID, stack size,
//! equipment slot or weapon family, stats and value, and for the fresh fighting rules the fight
//! weapon a weapon is, whether it is a pair and whether an off-hand item is a shield (#1908),
//! and the model it is drawn as there (#1910).
//! Loot, vendors, finds, recipes and quests refer to items by name ([`Catalog::named`]).
//!
//! The files are compiled in (no file I/O at run time, so WASM and replays see the same content);
//! a test checks the list below matches the directory. [`ItemTemplate::check`] stays the generic
//! validation; loading checks what spans items and files: a file's items fit its category, names
//! and IDs are unique, every item code names by ID ([`NAMED`], the starter grant and the great
//! weapons) is the item it means. [`mmorpg_core::max_equipped_stamina`] is computed from the catalog
//! when the ruleset is built ([`mmorpg_core::ruleset::Ruleset::new`]).

use std::sync::LazyLock;

use serde::Deserialize;
use strum::VariantArray;

use super::files::content_files;
use super::quests;
use mmorpg_core::authoring::Entries;
use mmorpg_core::authoring::STARTER_GRANT;
use mmorpg_core::content_sources::{self as sources, File, Sources, shape};
use mmorpg_core::{
    BOAR_HIDE, BOAR_TUSK, EquipmentSlot, GreatWeapon, HOLLOWPINE_BOAR_SPEAR, IRON_ORE,
    ItemCategory, ItemId, ItemStats, ItemTemplate, ItemValue, PlayerClass, WeaponFamily,
};

/// One file per item category; the stem names it (`CATEGORIES`).
const FILES: [(&str, &str); 7] = content_files!("items":
    "armour", "ore", "pelts", "provisions", "quest", "trophies", "weapons",
);

/// Each item file's category.
const CATEGORIES: [(&str, ItemCategory); 7] = [
    ("weapons", ItemCategory::Weapon),
    ("armour", ItemCategory::Armour),
    ("pelts", ItemCategory::Pelt),
    ("ore", ItemCategory::Ore),
    ("provisions", ItemCategory::Provisions),
    ("trophies", ItemCategory::Trophy),
    ("quest", ItemCategory::Quest),
];

/// The items code names by ID, with the name each must keep.
const NAMED: [(ItemId, &str); 8] = [
    (quests::CRAYFISH_LURE, "Crayfish Lure"),
    (quests::TARN_LURE, "Tarn Lure"),
    (IRON_ORE, "Iron Ore"),
    (BOAR_HIDE, "Boar Hide"),
    (BOAR_TUSK, "Boar Tusk"),
    (HOLLOWPINE_BOAR_SPEAR, "Hollowpine Boar-Spear"),
    (STARTER_GRANT[0].0, "Torn Fur"),
    (STARTER_GRANT[1].0, "Worn Dagger"),
];

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    /// By name.
    items: Entries<ItemSource>,
}

/// A bag item without `slot` or `weapon`; a main-hand weapon with a `weapon` family; other gear
/// with a `slot`.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ItemSource {
    id: u32,
    /// The most one bag slot holds; 1 when omitted.
    #[serde(default)]
    stack: Option<u16>,
    #[serde(default)]
    slot: Option<Slot>,
    #[serde(default)]
    weapon: Option<Family>,
    /// The fight weapon a weapon is under the fresh fighting rules (#1908): a file of
    /// `content/fight/weapons/` by name. A weapon without one has no moves there yet.
    #[serde(default)]
    fight: Option<String>,
    /// A weapon in each hand as one item (#1908): it takes both hands.
    #[serde(default)]
    pair: bool,
    /// An off-hand item that is a shield (#1908).
    #[serde(default)]
    shield: bool,
    /// The item's own model (#1910): the key of its entry in the `humanoid-equipment` bundle,
    /// e.g. `equipment.sword.arming`. A fresh fighter holds it; every fight weapon and shield
    /// names one.
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    stats: StatsSource,
    /// Copper; quest items have none.
    #[serde(default)]
    value: Option<u32>,
    /// Where the item comes from (#1655, campaign #1568 decision 8): a place or region name a
    /// settlement's `origins` can list; most items do not say yet.
    #[serde(default)]
    origin: Option<String>,
    /// The classes (by name) whose new characters start with the item equipped (#1884).
    #[serde(default)]
    starter: Vec<String>,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
}

/// The equipment slots besides the main hand, which a `weapon` family implies.
#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
enum Slot {
    OffHand,
    Head,
    Chest,
    Legs,
    Feet,
}

#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
enum Family {
    Sword,
    Mace,
    Dagger,
    Staff,
    Spear,
    Bow,
    TwoHanded,
}

#[derive(Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct StatsSource {
    #[serde(default)]
    stamina: u8,
    #[serde(default)]
    strength: u8,
    #[serde(default)]
    agility: u8,
    #[serde(default)]
    intellect: u8,
}

pub(crate) struct Catalog {
    /// In ID order.
    items: Vec<ItemTemplate>,
    /// Beside `items`.
    values: Vec<ItemValue>,
    /// Beside `items`: each item's origin, if it names one.
    origins: Vec<Option<&'static str>>,
    /// Each class's starter kit (#1884), in class then item order: the items a new character
    /// of the class starts with equipped.
    starters: Vec<(PlayerClass, ItemId)>,
}

/// One parsed item row: its template, value, origin and the classes it starts.
type Row = (
    ItemTemplate,
    ItemValue,
    Option<&'static str>,
    Vec<PlayerClass>,
);

fn parse_item(
    file: &str,
    category: ItemCategory,
    name: String,
    row: ItemSource,
) -> Result<Row, String> {
    let slot = match (row.slot, row.weapon) {
        (Some(_), Some(_)) => {
            return Err(format!(
                "{file}: {name:?}: a weapon's slot is the main hand"
            ));
        }
        (None, Some(_)) => Some(EquipmentSlot::MainHand),
        (Some(slot), None) => Some(match slot {
            Slot::OffHand => EquipmentSlot::OffHand,
            Slot::Head => EquipmentSlot::Head,
            Slot::Chest => EquipmentSlot::Chest,
            Slot::Legs => EquipmentSlot::Legs,
            Slot::Feet => EquipmentSlot::Feet,
        }),
        (None, None) => None,
    };
    let weapon = row.weapon.map(|family| match family {
        Family::Sword => WeaponFamily::Sword,
        Family::Mace => WeaponFamily::Mace,
        Family::Dagger => WeaponFamily::Dagger,
        Family::Staff => WeaponFamily::Staff,
        Family::Spear => WeaponFamily::Spear,
        Family::Bow => WeaponFamily::Bow,
        Family::TwoHanded => WeaponFamily::TwoHanded,
    });
    let fits = match category {
        ItemCategory::Weapon => weapon.is_some(),
        ItemCategory::Armour => slot.is_some() && weapon.is_none(),
        // A quest may lend gear.
        ItemCategory::Quest => true,
        ItemCategory::Pelt
        | ItemCategory::Ore
        | ItemCategory::Provisions
        | ItemCategory::Trophy => slot.is_none(),
    };
    if !fits {
        return Err(format!(
            "{file}: {name:?} is not a {} item",
            category.name()
        ));
    }
    let copper = match (category, row.value) {
        (ItemCategory::Quest, None) => 0,
        (ItemCategory::Quest, Some(_)) => {
            return Err(format!("{file}: {name:?}: a quest item is worth nothing"));
        }
        (_, Some(copper)) if copper > 0 => copper,
        _ => return Err(format!("{file}: {name:?} has no value")),
    };
    let fight = row
        .fight
        .as_deref()
        .map(|fight| {
            mmorpg_core::FightWeapon::named(fight)
                .ok_or_else(|| format!("{file}: {name:?}: {fight:?} names no fight weapon"))
        })
        .transpose()?;
    let template = ItemTemplate {
        id: ItemId::new(row.id),
        // Parsed once into a process-wide static: the name lives as long.
        name: name.leak(),
        max_stack: row.stack.unwrap_or(1),
        slot,
        weapon,
        fight,
        pair: row.pair,
        shield: row.shield,
        // Parsed once into a process-wide static, as the name.
        model: row.model.map(|model| &*model.leak()),
        stats: ItemStats {
            stamina: row.stats.stamina,
            strength: row.stats.strength,
            agility: row.stats.agility,
            intellect: row.stats.intellect,
        },
    };
    template
        .check()
        .map_err(|error| format!("{file}: {:?}: {error}", template.name))?;
    // Parsed once into a process-wide static, as the name.
    let origin = row.origin.map(|origin| &*origin.leak());
    let starter = row
        .starter
        .iter()
        .map(|class| {
            PlayerClass::VARIANTS
                .iter()
                .copied()
                .find(|candidate| candidate.name() == class)
                .ok_or_else(|| format!("{file}: {:?}: no class is named {class:?}", template.name))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !starter.is_empty() && template.slot.is_none() {
        return Err(format!(
            "{file}: {:?}: only gear starts equipped",
            template.name
        ));
    }
    Ok((template, ItemValue { copper, category }, origin, starter))
}

/// Each class's starter kit from the rows' `starter` lists (#1884): exactly one main-hand weapon
/// the class wields, which names a fight weapon (#1908), and at most one item per slot.
fn starter_kits(rows: &[Row]) -> Result<Vec<(PlayerClass, ItemId)>, String> {
    let mut starters = Vec::new();
    for &class in PlayerClass::VARIANTS {
        let kit: Vec<&ItemTemplate> = rows
            .iter()
            .filter(|(.., classes)| classes.contains(&class))
            .map(|(item, ..)| item)
            .collect();
        let weapons = kit
            .iter()
            .filter(|item| item.slot == Some(EquipmentSlot::MainHand))
            .count();
        if weapons != 1 {
            return Err(format!(
                "the {} starts with {weapons} main-hand weapons, not one",
                class.name()
            ));
        }
        if let Some(item) = kit.iter().find(|item| {
            item.weapon
                .is_some_and(|family| !family.wielded_by(Some(class)))
        }) {
            return Err(format!(
                "the {} cannot wield its starter {:?}",
                class.name(),
                item.name
            ));
        }
        // Every class starts with a weapon it can fight with under the fresh rules too (#1908).
        if let Some(item) = kit
            .iter()
            .find(|item| item.slot == Some(EquipmentSlot::MainHand) && item.fight.is_none())
        {
            return Err(format!(
                "the {}'s starter {:?} names no fight weapon",
                class.name(),
                item.name
            ));
        }
        if let Some(pair) = kit
            .iter()
            .enumerate()
            .find(|&(index, item)| kit[..index].iter().any(|other| other.slot == item.slot))
        {
            return Err(format!(
                "the {} starts with two items for {:?}'s slot",
                class.name(),
                pair.1.name
            ));
        }
        starters.extend(kit.iter().map(|item| (class, item.id)));
    }
    Ok(starters)
}

fn parse(files: &[(&str, &str)]) -> Result<Catalog, String> {
    let mut rows: Vec<Row> = Vec::new();
    for (stem, source) in files {
        let file = format!("items/{stem}.json");
        let category = CATEGORIES
            .iter()
            .find(|(name, _)| name == stem)
            .map(|&(_, category)| category)
            .ok_or_else(|| format!("{file}: no item category is named {stem:?}"))?;
        let source: Source =
            serde_json::from_str(source).map_err(|error| format!("{file}: {error}"))?;
        if source.version != 1 {
            return Err(format!("{file}: unknown version {}", source.version));
        }
        for (name, row) in source.items.0 {
            if rows.iter().any(|(item, ..)| item.name == name) {
                return Err(format!("{file}: {name:?} is defined twice"));
            }
            rows.push(parse_item(&file, category, name, row)?);
        }
    }
    rows.sort_by_key(|(item, ..)| item.id);
    if let Some(pair) = rows.windows(2).find(|pair| pair[0].0.id == pair[1].0.id) {
        return Err(format!(
            "{:?} and {:?} share ID {}",
            pair[0].0.name,
            pair[1].0.name,
            pair[0].0.id.get()
        ));
    }
    let mut items = Vec::with_capacity(rows.len());
    let mut values = Vec::with_capacity(rows.len());
    let mut origins = Vec::with_capacity(rows.len());
    let starters = starter_kits(&rows)?;
    for (item, value, origin, _) in rows {
        items.push(item);
        values.push(value);
        origins.push(origin);
    }
    let find = |id: ItemId| {
        items
            .binary_search_by_key(&id, |item| item.id)
            .ok()
            .map(|index| &items[index])
    };
    for (id, name) in NAMED {
        if find(id).map(|item| item.name) != Some(name) {
            return Err(format!("item {} is no longer {name:?}", id.get()));
        }
    }
    for (id, quantity) in STARTER_GRANT {
        if find(id).is_none_or(|item| item.max_stack < quantity) {
            return Err(format!(
                "the starter grant's {quantity} of item {} do not stack",
                id.get()
            ));
        }
    }
    // Every great weapon look is a two-handed weapon, and every two-handed weapon has a look.
    for item in &items {
        let two_handed = item.weapon == Some(WeaponFamily::TwoHanded);
        if two_handed != GreatWeapon::of_item(item.id).is_some() {
            return Err(format!(
                "{:?}: only a great weapon is two-handed",
                item.name
            ));
        }
    }
    if let Some(look) = GreatWeapon::VARIANTS
        .iter()
        .find(|look| find(look.item()).is_none())
    {
        return Err(format!("great weapon {look:?} has no item"));
    }
    Ok(Catalog {
        items,
        values,
        origins,
        starters,
    })
}

impl Catalog {
    /// Every item, in ID order.
    pub(crate) fn items(&self) -> &[ItemTemplate] {
        &self.items
    }

    /// Each item's value, beside [`Self::items`].
    pub(crate) fn values(&self) -> &[ItemValue] {
        &self.values
    }

    /// Each class's starter kit (#1884), in class then item order: the items a new character
    /// of the class starts with equipped; each starter weapon names a fight weapon (#1908).
    pub(crate) fn starters(&self) -> &[(PlayerClass, ItemId)] {
        &self.starters
    }

    /// Item `id`'s template.
    pub(crate) fn template(&self, id: ItemId) -> Option<&ItemTemplate> {
        self.items
            .binary_search_by_key(&id, |template| template.id)
            .ok()
            .map(|index| &self.items[index])
    }

    /// What one unit of item `id` is worth, and its category; `None` for an unknown item.
    pub(crate) fn value(&self, id: ItemId) -> Option<ItemValue> {
        self.items
            .binary_search_by_key(&id, |template| template.id)
            .ok()
            .map(|index| self.values[index])
    }

    /// Where item `id` comes from, if it names an origin (#1655).
    pub(crate) fn origin(&self, id: ItemId) -> Option<&'static str> {
        self.items
            .binary_search_by_key(&id, |template| template.id)
            .ok()
            .and_then(|index| self.origins[index])
    }

    /// The item called `name`.
    pub(crate) fn named(&self, name: &str) -> Result<ItemId, String> {
        self.items
            .iter()
            .find(|item| item.name == name)
            .map(|item| item.id)
            .ok_or_else(|| format!("unknown item {name:?}"))
    }
}

/// The item files the loaders read (#1591).
pub(crate) fn files() -> Vec<File> {
    File::dir("items", "items", &FILES, shape::<Source>)
}

/// The item catalog of `sources`.
pub(crate) fn load(sources: Sources) -> Result<Catalog, String> {
    parse(&sources.dir("items", &FILES))
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("items", schemars::schema_for!(Source))]
}

static CATALOG: LazyLock<Catalog> =
    LazyLock::new(|| load(sources::active()).expect("committed Greyhaven item catalog is valid"));

/// The catalog the zone runs on.
pub(crate) fn committed() -> &'static Catalog {
    &CATALOG
}

/// Where a catalog item comes from, if its definition names an origin (#1655, campaign #1568
/// decision 8).
#[must_use]
pub fn item_origin(item: ItemId) -> Option<&'static str> {
    CATALOG.origin(item)
}

/// The item files with `stem`'s replaced, for loader tests.
#[cfg(test)]
fn files_with(stem: &str, source: &'static str) -> Vec<(&'static str, &'static str)> {
    FILES
        .iter()
        .map(|&(name, text)| {
            if name == stem {
                (name, source)
            } else {
                (name, text)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The committed starter kit of `class`.
    fn class_starter_items(class: PlayerClass) -> impl Iterator<Item = ItemId> {
        committed()
            .starters()
            .iter()
            .filter(move |(starter, _)| *starter == class)
            .map(|&(_, item)| item)
    }

    #[test]
    fn the_compiled_file_list_matches_the_content_directory() {
        use super::super::files::{listed, stems};
        // `finds.json` adds to catalog items rather than defining them.
        let mut listed = listed("items");
        listed.retain(|stem| stem != "finds");
        assert_eq!(stems(&FILES), listed);
        for category in ItemCategory::ALL {
            assert!(
                CATEGORIES.iter().any(|&(_, other)| other == category),
                "{category:?} has a file"
            );
        }
    }

    #[test]
    fn the_catalog_loads_in_id_order_with_one_value_per_item() {
        let items = committed().items();
        assert_eq!(items.len(), 69);
        assert!(items.windows(2).all(|pair| pair[0].id < pair[1].id));
        assert_eq!(CATALOG.values.len(), items.len());
        // The heaviest piece of each slot: 3 + 3 + 2 + 5 + 1 + 1.
        assert_eq!(mmorpg_core::authoring::stamina_bound(items), 15);
        assert_eq!(committed().named("Worn Dagger"), Ok(ItemId::new(2)));
        assert!(committed().named("Golden Spoon").is_err());
    }

    /// Every class starts with one weapon it wields and can fight with in hand (#1884, owner
    /// decision 2026-12-13, #1908): the Warden with a shield beside its sword, the Rogue with a
    /// pair of daggers, the Arcanist and the Necromancer with a wand, the Druid with the staff,
    /// the Cleric with the mace.
    #[test]
    fn every_class_starts_with_a_weapon_it_can_fight_with_in_hand() {
        let kit = |class| -> Vec<&str> {
            class_starter_items(class)
                .map(|item| committed().template(item).unwrap().name)
                .collect()
        };
        assert_eq!(
            kit(PlayerClass::Warden),
            ["Worn Shortsword", "Worn Buckler"]
        );
        assert_eq!(kit(PlayerClass::Ranger), ["Worn Shortbow"]);
        assert_eq!(kit(PlayerClass::Rogue), ["Worn Daggers"]);
        assert_eq!(kit(PlayerClass::Cleric), ["Worn Mace"]);
        assert_eq!(kit(PlayerClass::Druid), ["Worn Staff"]);
        for class in [PlayerClass::Arcanist, PlayerClass::Necromancer] {
            assert_eq!(kit(class), ["Worn Wand"]);
        }
        let fights = |class| -> Vec<&str> {
            class_starter_items(class)
                .filter_map(|item| committed().template(item).unwrap().fight)
                .map(mmorpg_core::FightWeapon::name)
                .collect()
        };
        for (class, weapon) in [
            (PlayerClass::Warden, "sword"),
            (PlayerClass::Ranger, "bow"),
            (PlayerClass::Rogue, "daggers"),
            (PlayerClass::Cleric, "mace"),
            (PlayerClass::Druid, "staff"),
            (PlayerClass::Arcanist, "wand"),
            (PlayerClass::Necromancer, "wand"),
        ] {
            assert_eq!(fights(class), [weapon], "{class:?}");
        }
        let refused = |source| {
            parse(&files_with("weapons", source))
                .err()
                .expect("refused")
        };
        assert!(
            refused(
                r#"{"version": 1, "note": "", "items": {"Worn Dagger": {"id": 2, "weapon": "dagger", "value": 8, "starter": ["bard"]}}}"#
            )
            .contains("no class is named \"bard\"")
        );
    }

    #[test]
    fn loading_refuses_mismatched_categories_handles_and_duplicates() {
        let refused = |stem, source| parse(&files_with(stem, source)).err().expect("refused");
        let file = |items: &str| -> &'static str {
            format!(r#"{{"version": 1, "note": "", "items": {{{items}}}}}"#).leak()
        };
        // A pelt is a bag item.
        assert!(
            refused(
                "pelts",
                file(r#""Torn Fur": {"id": 1, "slot": "head", "value": 4}"#)
            )
            .contains("not a pelt item")
        );
        // Only quest items are worth nothing.
        assert!(
            refused("ore", file(r#""Iron Ore": {"id": 28, "stack": 20}"#)).contains("no value")
        );
        // Renumbering an item code names breaks its handle.
        assert!(
            refused(
                "ore",
                file(r#""Iron Ore": {"id": 99, "stack": 20, "value": 8}"#)
            )
            .contains("no longer \"Iron Ore\"")
        );
        // Gear stacks to one.
        assert!(
            refused(
                "weapons",
                file(r#""Worn Dagger": {"id": 2, "weapon": "dagger", "stack": 2, "value": 8}"#)
            )
            .contains("stacks to one")
        );
        // Names and IDs are unique across files.
        assert!(
            refused(
                "ore",
                file(r#""Torn Fur": {"id": 28, "stack": 20, "value": 8}"#)
            )
            .contains("defined twice")
        );
        assert!(
            refused(
                "ore",
                file(r#""Iron Lump": {"id": 1, "stack": 20, "value": 8}"#)
            )
            .contains("share ID 1")
        );
        // A fight weapon is one of the fight weapon files, only a weapon names one or is a
        // pair, and a shield is an off-hand item (#1908).
        assert!(
            refused(
                "weapons",
                file(
                    r#""Worn Dagger": {"id": 2, "weapon": "dagger", "fight": "club", "value": 8}"#
                )
            )
            .contains("names no fight weapon")
        );
        assert!(
            refused(
                "armour",
                file(r#""Pine Buckler": {"id": 5, "slot": "offHand", "pair": true, "value": 20}"#)
            )
            .contains("only a weapon")
        );
        assert!(
            refused(
                "armour",
                file(r#""Cloth Hood": {"id": 6, "slot": "head", "shield": true, "value": 15}"#)
            )
            .contains("a shield goes in the off hand")
        );
        // A fight weapon and a shield name their model, a model is an equipment entry's key,
        // and only gear has one (#1910).
        assert!(
            refused(
                "weapons",
                file(
                    r#""Worn Dagger": {"id": 2, "weapon": "dagger", "fight": "dagger", "value": 8}"#
                )
            )
            .contains("name their model")
        );
        assert!(
            refused(
                "armour",
                file(
                    r#""Pine Buckler": {"id": 5, "slot": "offHand", "shield": true, "value": 20}"#
                )
            )
            .contains("name their model")
        );
        assert!(
            refused(
                "weapons",
                file(
                    r#""Worn Dagger": {"id": 2, "weapon": "dagger", "model": "dagger.plain", "value": 8}"#
                )
            )
            .contains("an equipment entry's key")
        );
        assert!(
            refused(
                "ore",
                file(
                    r#""Iron Ore": {"id": 28, "stack": 20, "model": "equipment.load.sack", "value": 8}"#
                )
            )
            .contains("only gear names a model")
        );
        // Unknown fields are refused.
        assert!(
            refused(
                "ore",
                file(r#""Iron Ore": {"id": 28, "stack": 20, "value": 8, "weight": 2}"#)
            )
            .contains("unknown field")
        );
    }
}
