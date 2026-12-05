//! Greyhaven's item catalog (#1595), authored as data: `content/greyhaven/items/<category>.json`,
//! one file per [`ItemCategory`], each item defined once, by name, with its stable ID, stack size,
//! equipment slot or weapon family, stats and value. Loot, vendors, finds, recipes and quests
//! refer to items by name ([`Catalog::named`]).
//!
//! The files are compiled in (no file I/O at run time, so WASM and replays see the same content);
//! a test checks the list below matches the directory. [`ItemTemplate::check`] stays the generic
//! validation; loading checks what spans items and files: a file's items fit its category, names
//! and IDs are unique, every item code names by ID ([`NAMED`], the starter grant and the great
//! weapons) is the item it means, and [`crate::max_equipped_stamina`] is computed from the
//! loaded catalog.

use std::sync::LazyLock;

use serde::Deserialize;
use strum::VariantArray;

use super::files::content_files;
use super::quests;
use crate::content::entries::Entries;
use crate::content::sources::{self, File, Sources, shape};
use crate::inventory::STARTER_GRANT;
use crate::{
    BOAR_HIDE, BOAR_TUSK, EquipmentSlot, GreatWeapon, HOLLOWPINE_BOAR_SPEAR, IRON_ORE,
    ItemCategory, ItemId, ItemStats, ItemTemplate, ItemValue, WeaponFamily,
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
const NAMED: [(ItemId, &str); 32] = [
    (quests::SUNKEN_RELIC, "Sunken Relic"),
    (quests::WOLF_PELT, "Wolf Pelt"),
    (quests::SUPPLY_SACK, "Supply Sack"),
    (quests::BOAR_TUSK, "Boar Tusk"),
    (quests::STOLEN_GRAIN_SACK, "Stolen Grain Sack"),
    (quests::LURKER_SCALE, "Lurker Scale"),
    (quests::REDBRAND_ORDERS, "Redbrand Orders"),
    (quests::TRIAL_BLADE, "Wulfric's Trial Blade"),
    (quests::TRIAL_STAFF, "Wulfric's Trial Staff"),
    (quests::TRIAL_MACE, "Wulfric's Trial Mace"),
    (quests::CLEAN_BANDAGE, "Clean Bandage"),
    (quests::FEVER_DRAUGHT, "Fever Draught"),
    (quests::FORGED_TOLL_PASS, "Forged Toll Pass"),
    (quests::BERTILS_LOCKET, "Bertil's Locket"),
    (quests::TAINTED_MUTTON, "Tainted Mutton"),
    (quests::WOLF_SNARE, "Wolf Snare"),
    (quests::BARROW_TORC, "Barrow Torc"),
    (quests::SIGNAL_TINDER, "Signal Tinder"),
    (quests::ORDER_POUCH, "Redbrand Order Pouch"),
    (quests::ROPE_BLOCK, "Rope Block"),
    (quests::SMUGGLERS_TOKEN, "Smuggler's Token"),
    (quests::CRAYFISH_LURE, "Crayfish Lure"),
    (quests::NET_WEIGHT, "Brann's Net Weight"),
    (quests::TARN_LURE, "Tarn Lure"),
    (quests::CROWN_TRACK_SKETCH, "Crown Track Sketch"),
    (quests::NETCUTTERS_HOOK, "Netcutter's Hook"),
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
    _note: crate::content::sources::Note,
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
    #[serde(default)]
    stats: StatsSource,
    /// Copper; quest items have none.
    #[serde(default)]
    value: Option<u32>,
    #[serde(default, rename = "note")]
    _note: crate::content::sources::Note,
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
    max_equipped_stamina: u16,
}

fn parse_item(
    file: &str,
    category: ItemCategory,
    name: String,
    row: ItemSource,
) -> Result<(ItemTemplate, ItemValue), String> {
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
    let template = ItemTemplate {
        id: ItemId::new(row.id),
        // Parsed once into a process-wide static: the name lives as long.
        name: name.leak(),
        max_stack: row.stack.unwrap_or(1),
        slot,
        weapon,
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
    Ok((template, ItemValue { copper, category }))
}

fn parse(files: &[(&str, &str)]) -> Result<Catalog, String> {
    let mut rows: Vec<(ItemTemplate, ItemValue)> = Vec::new();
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
            if rows.iter().any(|(item, _)| item.name == name) {
                return Err(format!("{file}: {name:?} is defined twice"));
            }
            rows.push(parse_item(&file, category, name, row)?);
        }
    }
    rows.sort_by_key(|(item, _)| item.id);
    if let Some(pair) = rows.windows(2).find(|pair| pair[0].0.id == pair[1].0.id) {
        return Err(format!(
            "{:?} and {:?} share ID {}",
            pair[0].0.name,
            pair[1].0.name,
            pair[0].0.id.get()
        ));
    }
    let (items, values): (Vec<ItemTemplate>, Vec<ItemValue>) = rows.into_iter().unzip();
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
    let max_equipped_stamina = crate::equipment::stamina_bound(&items);
    Ok(Catalog {
        items,
        values,
        max_equipped_stamina,
    })
}

impl Catalog {
    /// Every item, in ID order.
    pub(crate) fn items(&self) -> &[ItemTemplate] {
        &self.items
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

/// Every item, in ID order.
pub(crate) fn catalog() -> &'static [ItemTemplate] {
    CATALOG.items()
}

/// The largest stamina any combination of catalog items reaches.
pub(crate) fn max_equipped_stamina() -> u16 {
    CATALOG.max_equipped_stamina
}

/// What one unit of a catalog item is worth, and its category; `None` for an unknown item.
#[must_use]
pub fn item_value(item: ItemId) -> Option<ItemValue> {
    CATALOG.value(item)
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
        let items = catalog();
        assert_eq!(items.len(), 57);
        assert!(items.windows(2).all(|pair| pair[0].id < pair[1].id));
        assert_eq!(CATALOG.values.len(), items.len());
        // The heaviest piece of each slot: 3 + 3 + 2 + 5 + 1 + 1.
        assert_eq!(max_equipped_stamina(), 15);
        assert_eq!(committed().named("Worn Dagger"), Ok(ItemId::new(2)));
        assert!(committed().named("Golden Spoon").is_err());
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
