//! Greyhaven Vale's economy (#1558), authored as data and parsed once:
//!
//! - `content/greyhaven/items/values.json`: each catalog item's value and category;
//! - `content/greyhaven/vendors/<vendor>.json`: one vendor NPC each, named, with its markup over
//!   value, its offers (an optional price override, a recipe's materials) and its buy-back rate
//!   per item category;
//! - `content/greyhaven/loot/<family>.json`: the loot tables of one creature family, by creature
//!   name.
//!
//! The files are compiled in (no file I/O at run time, so WASM and replays see the same content);
//! a test checks the lists below match the directories. [`LootTable::new`], [`VendorStock::new`]
//! and [`BuyRates::new`] stay the only generic validation; loading resolves names and checks what
//! spans files: every catalog item is valued once, each vendor NPC exists and the named ones are
//! bound, each creature's table sits in its family's file, every creature that drops loot has a
//! table, and no vendor buys an item back for as much as any vendor sells it.

use std::fmt;
use std::marker::PhantomData;
use std::sync::LazyLock;

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};

use crate::{
    BuyRates, CreatureTemplateId, EquipmentSlot, ITEM_CATALOG, ItemCategory, ItemId, ItemValue,
    LootOutcome, LootTable, NpcId, VendorOffer, VendorStock, item_template,
};

/// Innkeeper Bram Tolliver, who sells the starter stock.
pub const STARTER_VENDOR: NpcId = NpcId::new(3);
/// Trader Maren at Fenford (#826).
pub const FENFORD_TRADER: NpcId = NpcId::new(42);
/// Smith Wulfric Hale at the Outpost smithy, who makes the boar-spear (#917).
pub const SMITH: NpcId = NpcId::new(43);

/// `[(file stem, contents)]` of `content/greyhaven/<dir>/<stem>.json`, compiled in.
macro_rules! content_files {
    ($dir:literal: $($stem:literal),+ $(,)?) => {
        [$((
            $stem,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../content/greyhaven/",
                $dir,
                "/",
                $stem,
                ".json"
            )),
        )),+]
    };
}

const VALUES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/items/values.json"
));

const VENDORS: [(&str, &str); 3] =
    content_files!("vendors": "bram-tolliver", "trader-maren", "wulfric-hale");

/// One file per creature family of `creatures.json`; the stem is the family.
const LOOT: [(&str, &str); 18] = content_files!("loot":
    "adder", "badger", "bat", "bear", "boar", "crayfish", "lurker", "lynx", "marauder",
    "mirefin", "ogre", "ram", "redbrand", "spider", "stag", "toad", "vermin", "wolf",
);

/// A JSON object read as its entries in authored order, refusing a repeated key (a plain map
/// would keep only the last).
struct Entries<T>(Vec<(String, T)>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Entries<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct EntriesVisitor<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for EntriesVisitor<T> {
            type Value = Entries<T>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object without repeated keys")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, T)> = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, T>()? {
                    if entries.iter().any(|(other, _)| *other == key) {
                        return Err(serde::de::Error::custom(format!("{key:?} appears twice")));
                    }
                    entries.push((key, value));
                }
                Ok(Entries(entries))
            }
        }
        deserializer.deserialize_map(EntriesVisitor(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValuesSource {
    version: u32,
    #[serde(rename = "note")]
    _note: serde::de::IgnoredAny,
    items: Entries<ValueSource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValueSource {
    #[serde(default)]
    value: u32,
    #[serde(default)]
    category: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VendorSource {
    version: u32,
    /// The vendor NPC's name.
    npc: String,
    #[serde(rename = "note")]
    _note: serde::de::IgnoredAny,
    /// Percent of value charged for an offer without its own price.
    markup: u32,
    offers: Vec<OfferSource>,
    /// Percent of value paid back per category name, `default` for the rest.
    buys: Entries<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfferSource {
    item: String,
    #[serde(default)]
    price: Option<u32>,
    #[serde(default)]
    materials: Entries<u16>,
}

impl<T> Default for Entries<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LootSource {
    version: u32,
    tables: Vec<TableSource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TableSource {
    /// A creature template's name in `creatures.json`.
    creature: String,
    #[serde(default, rename = "note")]
    _note: serde::de::IgnoredAny,
    copper: [u32; 2],
    outcomes: Vec<OutcomeSource>,
}

/// Nothing without an `item`; otherwise one stack of `quantity`, `[1, 1]` when omitted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutcomeSource {
    weight: u16,
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    quantity: Option<[u16; 2]>,
}

struct Economy {
    /// Indexed by item ID; `None` for an ID outside the catalog.
    values: Vec<Option<ItemValue>>,
    vendors: Vec<(NpcId, VendorStock)>,
    loot: Vec<(CreatureTemplateId, LootTable)>,
}

fn item_named(name: &str) -> Result<ItemId, String> {
    ITEM_CATALOG
        .iter()
        .find(|item| item.name == name)
        .map(|item| item.id)
        .ok_or_else(|| format!("unknown item {name:?}"))
}

fn version(file: &str, version: u32) -> Result<(), String> {
    if version == 1 {
        Ok(())
    } else {
        Err(format!("{file}: unknown version {version}"))
    }
}

fn parse_values(source: &str) -> Result<Vec<Option<ItemValue>>, String> {
    let source: ValuesSource =
        serde_json::from_str(source).map_err(|error| format!("items/values.json: {error}"))?;
    version("items/values.json", source.version)?;
    let len = ITEM_CATALOG
        .iter()
        .map(|item| item.id.get() as usize)
        .max()
        .unwrap_or(0)
        + 1;
    let mut values = vec![None; len];
    for (name, row) in source.items.0 {
        let item = item_template(item_named(&name)?).expect("named items are catalog items");
        let category = match (row.category.as_deref(), item.slot) {
            (Some(category), _) => ItemCategory::from_name(category)
                .ok_or_else(|| format!("{name:?}: unknown category {category:?}"))?,
            (None, Some(EquipmentSlot::MainHand)) if item.weapon.is_some() => ItemCategory::Weapon,
            (None, Some(_)) => ItemCategory::Armour,
            (None, None) => return Err(format!("{name:?}: a bag item names its category")),
        };
        if (category == ItemCategory::Quest) != (row.value == 0) {
            return Err(format!("{name:?}: every item but a quest item has a value"));
        }
        values[item.id.get() as usize] = Some(ItemValue {
            copper: row.value,
            category,
        });
    }
    if let Some(missing) = ITEM_CATALOG
        .iter()
        .find(|item| values[item.id.get() as usize].is_none())
    {
        return Err(format!("{:?} has no value", missing.name));
    }
    Ok(values)
}

fn parse_vendor(
    file: &str,
    source: &str,
    values: &[Option<ItemValue>],
) -> Result<(NpcId, VendorStock), String> {
    let source: VendorSource =
        serde_json::from_str(source).map_err(|error| format!("{file}: {error}"))?;
    version(file, source.version)?;
    let mut named = super::units::npcs()
        .into_iter()
        .filter(|npc| npc.name == source.npc);
    let npc = match (named.next(), named.next()) {
        (Some(npc), None) => npc.id,
        _ => return Err(format!("{file}: no single NPC is named {:?}", source.npc)),
    };
    let offers = source
        .offers
        .into_iter()
        .map(|offer| {
            let item = item_named(&offer.item)?;
            let value = values[item.get() as usize].map_or(0, |value| value.copper);
            let price = match offer.price {
                Some(price) => price,
                // Rounded up, so a marked-up price never falls below value.
                None => u32::try_from((u64::from(value) * u64::from(source.markup)).div_ceil(100))
                    .map_err(|_| format!("{file}: {:?} costs too much", offer.item))?,
            };
            let materials = offer
                .materials
                .0
                .iter()
                .map(|(material, quantity)| Ok((item_named(material)?, *quantity)))
                .collect::<Result<Vec<_>, String>>()?;
            Ok(VendorOffer {
                item,
                price,
                // Parsed once into a process-wide static: a recipe's materials live as long.
                materials: materials.leak(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut rates = Vec::new();
    let mut default = None;
    for (category, rate) in source.buys.0 {
        if category == "default" {
            default = Some(rate);
        } else {
            let category = ItemCategory::from_name(&category)
                .ok_or_else(|| format!("{file}: buys unknown category {category:?}"))?;
            rates.push((category, rate));
        }
    }
    let buys = BuyRates::new(&rates, default).map_err(|error| format!("{file}: {error}"))?;
    let stock = VendorStock::new(&offers).map_err(|error| format!("{file}: {error}"))?;
    Ok((npc, stock.buying(buys)))
}

fn parse_loot(family: &str, source: &str) -> Result<Vec<(CreatureTemplateId, LootTable)>, String> {
    let file = format!("loot/{family}.json");
    let source: LootSource =
        serde_json::from_str(source).map_err(|error| format!("{file}: {error}"))?;
    version(&file, source.version)?;
    let templates = super::units::creature_templates();
    source
        .tables
        .into_iter()
        .map(|row| {
            let template = templates
                .iter()
                .find(|template| template.name == row.creature)
                .ok_or_else(|| format!("{file}: unknown creature {:?}", row.creature))?;
            if template.family.name() != family {
                return Err(format!(
                    "{file}: {:?} is of the {} family",
                    row.creature,
                    template.family.name()
                ));
            }
            let outcomes = row
                .outcomes
                .into_iter()
                .map(|outcome| match (outcome.item, outcome.quantity) {
                    (None, None) => Ok(LootOutcome::Nothing {
                        weight: outcome.weight,
                    }),
                    (Some(item), quantity) => Ok(LootOutcome::Item {
                        weight: outcome.weight,
                        item: item_named(&item)?,
                        quantity: quantity.unwrap_or([1, 1]),
                    }),
                    (None, Some(_)) => Err(format!(
                        "{file}: {:?}: a quantity without an item",
                        row.creature
                    )),
                })
                .collect::<Result<Vec<_>, String>>()?;
            let table = LootTable::new(row.copper, &outcomes)
                .map_err(|error| format!("{file}: {:?}: {error}", row.creature))?;
            Ok((template.id, table))
        })
        .collect()
}

fn parse_economy(
    values: &str,
    vendor_files: &[(&str, &str)],
    loot_files: &[(&str, &str)],
) -> Result<Economy, String> {
    let values = parse_values(values)?;

    let mut vendors: Vec<(NpcId, VendorStock)> = Vec::with_capacity(vendor_files.len());
    for (stem, source) in vendor_files {
        let (npc, stock) = parse_vendor(&format!("vendors/{stem}.json"), source, &values)?;
        if vendors.iter().any(|(id, _)| *id == npc) {
            return Err(format!(
                "vendors/{stem}.json: NPC {} has two files",
                npc.get()
            ));
        }
        vendors.push((npc, stock));
    }
    if let Some(missing) = [STARTER_VENDOR, FENFORD_TRADER, SMITH]
        .into_iter()
        .find(|npc| vendors.iter().all(|(id, _)| id != npc))
    {
        return Err(format!("named vendor NPC {} has no file", missing.get()));
    }
    // Buying back for as much as a vendor sells would mint copper by trading in circles.
    for item in ITEM_CATALOG {
        let sold_for = vendors
            .iter()
            .filter_map(|(_, stock)| {
                stock
                    .offers()
                    .iter()
                    .find(|offer| offer.item == item.id)
                    .map(|offer| offer.price)
            })
            .min();
        let bought_for = vendors
            .iter()
            .filter_map(|(_, stock)| {
                values[item.id.get() as usize].and_then(|value| stock.buys().price(value))
            })
            .max();
        if let (Some(sold_for), Some(bought_for)) = (sold_for, bought_for)
            && bought_for >= sold_for
        {
            return Err(format!(
                "{:?} is bought back for {bought_for} but sold for {sold_for}",
                item.name
            ));
        }
    }

    let mut loot: Vec<(CreatureTemplateId, LootTable)> = Vec::new();
    for (family, source) in loot_files {
        for (template, table) in parse_loot(family, source)? {
            if loot.iter().any(|(id, _)| *id == template) {
                return Err(format!(
                    "loot/{family}.json: creature {} has two tables",
                    template.get()
                ));
            }
            loot.push((template, table));
        }
    }
    if let Some(missing) = super::units::creature_templates()
        .iter()
        .filter(|template| template.prop().is_none())
        .find(|template| loot.iter().all(|(id, _)| *id != template.id))
    {
        return Err(format!("{:?} has no loot table", missing.name));
    }
    loot.sort_by_key(|(template, _)| *template);

    Ok(Economy {
        values,
        vendors,
        loot,
    })
}

static ECONOMY: LazyLock<Economy> = LazyLock::new(|| {
    parse_economy(VALUES, &VENDORS, &LOOT).expect("committed Greyhaven economy is valid")
});

/// What one unit of a catalog item is worth, and its category; `None` for an unknown item.
#[must_use]
pub fn item_value(item: ItemId) -> Option<ItemValue> {
    usize::try_from(item.get())
        .ok()
        .and_then(|index| ECONOMY.values.get(index))
        .copied()
        .flatten()
}

/// The loot table of a creature template; unknown templates have none, and callers must not
/// substitute another reward.
#[must_use]
pub fn loot_table(template: CreatureTemplateId) -> Option<&'static LootTable> {
    ECONOMY
        .loot
        .binary_search_by_key(&template, |(id, _)| *id)
        .ok()
        .map(|index| &ECONOMY.loot[index].1)
}

/// Every vendor NPC's stock, in file order.
pub(crate) fn vendors() -> Vec<(NpcId, VendorStock)> {
    ECONOMY.vendors.clone()
}

fn stock_of(npc: NpcId) -> VendorStock {
    ECONOMY
        .vendors
        .iter()
        .find(|(id, _)| *id == npc)
        .map(|(_, stock)| stock.clone())
        .expect("loading checks each named vendor has a stock")
}

/// Bram Tolliver's stock ([`STARTER_VENDOR`]).
#[must_use]
pub fn starter_vendor_stock() -> VendorStock {
    stock_of(STARTER_VENDOR)
}

/// Trader Maren's stock at Fenford ([`FENFORD_TRADER`], #826).
#[must_use]
pub fn fenford_trader_stock() -> VendorStock {
    stock_of(FENFORD_TRADER)
}

/// The Outpost smith's stock ([`SMITH`], #917): the boar-spear recipe and the great weapons.
#[must_use]
pub fn smith_stock() -> VendorStock {
    stock_of(SMITH)
}

/// The values file and one vendor file per stem, for loader tests.
#[cfg(test)]
fn vendor_files_with(stem: &str, source: &'static str) -> Vec<(&'static str, &'static str)> {
    VENDORS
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
    use crate::{BOAR_HIDE, BOAR_TUSK, HOLLOWPINE_BOAR_SPEAR, IRON_ORE};
    use std::collections::BTreeMap;

    fn listed(dir: &str) -> Vec<String> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/greyhaven/");
        let mut stems: Vec<String> = std::fs::read_dir(format!("{path}{dir}"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        stems.sort();
        stems
    }

    #[test]
    fn the_compiled_file_lists_match_the_content_directories() {
        let stems = |files: &[(&str, &str)]| {
            let mut stems: Vec<String> = files.iter().map(|(stem, _)| (*stem).into()).collect();
            stems.sort();
            stems
        };
        assert_eq!(stems(&VENDORS), listed("vendors"));
        assert_eq!(stems(&LOOT), listed("loot"));
    }

    #[test]
    fn every_catalog_item_is_valued_and_only_quest_items_are_worth_nothing() {
        for item in ITEM_CATALOG {
            let value = item_value(item.id).expect("every catalog item is valued");
            // The lent trial arms and quest supplies (#1019) are items 36 to 55.
            let quest = (36..=55).contains(&item.id.get());
            assert_eq!(
                value.category == ItemCategory::Quest,
                quest,
                "{}",
                item.name
            );
            assert_eq!(value.copper == 0, quest, "{}", item.name);
        }
        assert_eq!(item_value(ItemId::new(0)), None);
        assert_eq!(item_value(ItemId::new(99)), None);
        // Derived from the slot unless the file says otherwise.
        let category = |item| item_value(item).unwrap().category;
        assert_eq!(category(HOLLOWPINE_BOAR_SPEAR), ItemCategory::Weapon);
        assert_eq!(category(ItemId::new(5)), ItemCategory::Armour);
        assert_eq!(category(ItemId::new(36)), ItemCategory::Quest);
        assert_eq!(category(IRON_ORE), ItemCategory::Ore);
    }

    #[test]
    fn each_vendor_resolves_by_name_and_prices_from_value() {
        let names: BTreeMap<NpcId, String> = super::super::units::npcs()
            .into_iter()
            .map(|npc| (npc.id, npc.name))
            .collect();
        let bound: Vec<(NpcId, &str)> = vendors()
            .iter()
            .map(|(npc, _)| (*npc, names[npc].as_str()))
            .collect();
        assert_eq!(
            bound,
            [
                (STARTER_VENDOR, "Innkeeper Bram Tolliver"),
                (FENFORD_TRADER, "Trader Maren"),
                (SMITH, "Smith Wulfric Hale"),
            ]
        );
        // Bram at value with the dagger's override, Maren a quarter over, rounded up.
        let bram = starter_vendor_stock();
        assert_eq!(bram.offer(0).map(|offer| offer.price), Some(4));
        assert_eq!(bram.offer(1).map(|offer| offer.price), Some(12));
        let maren = fenford_trader_stock();
        assert_eq!(maren.offer(0).map(|offer| offer.price), Some(15));
        assert_eq!(maren.offer(2).map(|offer| offer.price), Some(19));
        assert_eq!(maren.offer(6).map(|offer| offer.price), Some(45));
    }

    #[test]
    fn vendors_buy_back_by_category_at_their_own_rates() {
        let (bram, maren, smith) = (
            starter_vendor_stock(),
            fenford_trader_stock(),
            smith_stock(),
        );
        let prices =
            |item| [&bram, &maren, &smith].map(|stock: &VendorStock| stock.sale_price(item));
        // Ore: the smith pays twice the trader's rate.
        assert_eq!(prices(IRON_ORE), [Some(1), Some(2), Some(4)]);
        // A great weapon: the smith pays most, the innkeeper least.
        assert_eq!(prices(ItemId::new(32)), [Some(9), Some(15), Some(24)]);
        // Provisions: the innkeeper pays best and the smith refuses them.
        assert_eq!(prices(ItemId::new(20)), [Some(2), Some(1), None]);
        // A fur is worth little anywhere, but at least one copper where it is bought.
        assert_eq!(prices(ItemId::new(1)), [Some(1), Some(1), Some(1)]);
        // Quest items are refused by everyone.
        assert_eq!(prices(ItemId::new(39)), [None, None, None]);
    }

    #[test]
    fn the_smiths_boar_spear_takes_ore_hides_and_tusks() {
        let spear = smith_stock().offer(0).expect("the smith's first offer");
        assert_eq!(spear.item, HOLLOWPINE_BOAR_SPEAR);
        assert_eq!(spear.price, 20);
        assert_eq!(
            spear.materials,
            [(IRON_ORE, 4), (BOAR_HIDE, 2), (BOAR_TUSK, 2)]
        );
    }

    #[test]
    fn every_creature_that_drops_loot_has_a_table_in_its_familys_file() {
        for template in super::super::units::creature_templates() {
            assert_eq!(
                loot_table(template.id).is_some(),
                template.prop().is_none(),
                "{}",
                template.name
            );
        }
    }

    #[test]
    fn loading_refuses_unresolved_names_and_cross_file_mistakes() {
        let refused = |vendors: &[(&str, &str)]| {
            parse_economy(VALUES, vendors, &LOOT)
                .err()
                .expect("refused")
        };
        let unknown_npc = r#"{"version": 1, "npc": "Nobody", "note": "", "markup": 100,
            "offers": [{"item": "Worn Boots"}], "buys": {}}"#;
        assert!(
            refused(&vendor_files_with("trader-maren", unknown_npc)).contains("\"Nobody\""),
            "an unknown NPC"
        );
        let unknown_item = r#"{"version": 1, "npc": "Trader Maren", "note": "", "markup": 100,
            "offers": [{"item": "Golden Spoon"}], "buys": {}}"#;
        assert!(refused(&vendor_files_with("trader-maren", unknown_item)).contains("Golden Spoon"));
        let quest_buyer = r#"{"version": 1, "npc": "Trader Maren", "note": "", "markup": 100,
            "offers": [{"item": "Worn Boots"}], "buys": {"quest": 10}}"#;
        assert!(refused(&vendor_files_with("trader-maren", quest_buyer)).contains("quest"));
        // Paying back the full value of boots Bram sells at value would mint copper.
        let circular = r#"{"version": 1, "npc": "Trader Maren", "note": "", "markup": 100,
            "offers": [{"item": "Worn Boots"}], "buys": {"armour": 100}}"#;
        assert!(refused(&vendor_files_with("trader-maren", circular)).contains("bought back"));
        // The named vendor handles must stay bound.
        let elsewhere = r#"{"version": 1, "npc": "Innkeeper Bram Tolliver", "note": "",
            "markup": 100, "offers": [{"item": "Worn Boots"}], "buys": {}}"#;
        assert!(refused(&vendor_files_with("trader-maren", elsewhere)).contains("two files"));

        let wrong_family = [(
            "wolf",
            r#"{"version": 1, "tables": [
            {"creature": "Young Boar", "copper": [0, 0], "outcomes": [{"weight": 1}]}]}"#,
        )];
        assert!(
            parse_economy(VALUES, &VENDORS, &wrong_family)
                .err()
                .expect("refused")
                .contains("boar family")
        );
        let unknown_creature = [(
            "wolf",
            r#"{"version": 1, "tables": [
            {"creature": "Dire Wolf", "copper": [0, 0], "outcomes": [{"weight": 1}]}]}"#,
        )];
        assert!(
            parse_economy(VALUES, &VENDORS, &unknown_creature)
                .err()
                .expect("refused")
                .contains("Dire Wolf")
        );
        // Dropping a family's file leaves its creatures without loot.
        assert!(
            parse_economy(VALUES, &VENDORS, &LOOT[1..])
                .err()
                .expect("refused")
                .contains("no loot table")
        );

        let repeated = r#"{"version": 1, "note": "", "items": {
            "Torn Fur": {"value": 4, "category": "pelt"},
            "Torn Fur": {"value": 5, "category": "pelt"}}}"#;
        assert!(
            parse_values(repeated)
                .expect_err("refused")
                .contains("twice")
        );
        let missing = r#"{"version": 1, "note": "", "items": {
            "Torn Fur": {"value": 4, "category": "pelt"}}}"#;
        assert!(
            parse_values(missing)
                .expect_err("refused")
                .contains("no value")
        );
    }
}
