//! Greyhaven Vale's economy (#1558), authored as data and parsed once:
//!
//! - `content/greyhaven/vendors/<vendor>.json`: one vendor NPC each, named, with its markup over
//!   value, its offers (an optional price override, a recipe's materials) and its buy-back rate
//!   per item category;
//! - `content/greyhaven/loot/<family>.json`: the loot tables of one creature family, by creature
//!   name.
//!
//! Each item's value and category belong to its definition in `content/greyhaven/items/`
//! ([`super::items`], #1595).
//!
//! The files are compiled in (no file I/O at run time, so WASM and replays see the same content);
//! a test checks the lists below match the directories. [`LootTable::new`], [`VendorStock::new`]
//! and [`BuyRates::new`] stay the only generic validation; loading resolves names and checks what
//! spans files: each vendor NPC exists and the named ones are bound, each creature's table sits in
//! its family's file, every creature that drops loot has a table, and no vendor buys an item back
//! for as much as any vendor sells it.

use std::sync::LazyLock;

use serde::Deserialize;

use mmorpg_core::{
    BuyRates, CreatureTemplateId, ItemCategory, LimitScope, LootOutcome, LootTable, NpcId,
    OfferLimit, VendorOffer, VendorStock,
};

/// Innkeeper Bram Tolliver, who sells the starter stock.
pub const STARTER_VENDOR: NpcId = NpcId::new(3);
/// Trader Maren at Fenford (#826).
pub const FENFORD_TRADER: NpcId = NpcId::new(42);
/// Smith Wulfric Hale at the Outpost smithy, who makes the boar-spear (#917).
pub const SMITH: NpcId = NpcId::new(43);

use super::items::Catalog;
use super::settlement_model::Settlements;
use mmorpg_core::authoring::Entries;
use mmorpg_core::content_files;
use mmorpg_core::content_sources::{self as sources, File, Sources, shape};
use mmorpg_core::{CreatureTemplate, Npc};

const VENDORS: [(&str, &str); 3] =
    content_files!("greyhaven/vendors": "bram-tolliver", "trader-maren", "wulfric-hale");

/// One file per creature family of `creatures/`; the stem is the family.
const LOOT: [(&str, &str); 18] = content_files!("greyhaven/loot":
    "adder", "badger", "bat", "bear", "boar", "crayfish", "lurker", "lynx", "marauder",
    "mirefin", "ogre", "ram", "redbrand", "spider", "stag", "toad", "vermin", "wolf",
);

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct VendorSource {
    version: u32,
    /// The vendor NPC's name.
    npc: String,
    #[serde(rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    /// Percent of value charged for an offer without its own price; for a settlement person
    /// (`settlements/<settlement>.json`, #1655) its settlement resolves it instead.
    #[serde(default)]
    markup: Option<u32>,
    offers: Vec<OfferSource>,
    /// Percent of value paid back per category name, `default` for the rest; for a settlement
    /// person its settlement resolves it instead.
    #[serde(default)]
    buys: Option<Entries<u16>>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct OfferSource {
    item: String,
    #[serde(default)]
    price: Option<u32>,
    #[serde(default)]
    materials: Entries<u16>,
    /// Absent for the default, an unlimited offer (#1589).
    #[serde(default)]
    limit: Option<LimitSource>,
}

/// An offer's limit (#1589): exactly one of `per_player` and `global`, and its refill period in
/// minutes of the zone clock.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct LimitSource {
    #[serde(default)]
    per_player: Option<u16>,
    #[serde(default)]
    global: Option<u16>,
    refill_minutes: u32,
}

fn parse_limit(file: &str, item: &str, limit: &LimitSource) -> Result<OfferLimit, String> {
    let (scope, count) = match (limit.per_player, limit.global) {
        (Some(count), None) => (LimitScope::PerPlayer, count),
        (None, Some(count)) => (LimitScope::Global, count),
        _ => {
            return Err(format!(
                "{file}: {item:?}'s limit names exactly one of per_player and global"
            ));
        }
    };
    let refill_ticks = limit
        .refill_minutes
        .checked_mul(60 * u32::from(mmorpg_core::TICK_HZ))
        .ok_or_else(|| format!("{file}: {item:?} refills too slowly"))?;
    Ok(OfferLimit {
        scope,
        count,
        refill_ticks,
    })
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct LootSource {
    version: u32,
    tables: Vec<TableSource>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct TableSource {
    /// A creature template's name in `creatures/<family>.json`.
    creature: String,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    copper: [u32; 2],
    outcomes: Vec<OutcomeSource>,
}

/// Nothing without an `item`; otherwise one stack of `quantity`, `[1, 1]` when omitted.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct OutcomeSource {
    weight: u16,
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    quantity: Option<[u16; 2]>,
}

pub(crate) struct Economy {
    vendors: Vec<(NpcId, VendorStock)>,
    loot: Vec<(CreatureTemplateId, LootTable)>,
}

/// What a vendor charges and pays back, and for a settlement trader the item origins its
/// settlement carries.
struct Terms<'a> {
    markup: u32,
    buys: Vec<(String, u16)>,
    origins: Option<&'a [String]>,
}

/// A vendor's terms: its file's own, or for a trader of a migrated settlement (#1655) the
/// settlement's resolution. Both at once are two equally authoritative values for one property
/// (campaign #1568 decision 2), so loading refuses them rather than pick one.
fn terms<'a>(
    file: &str,
    source: &VendorSource,
    settlements: &'a Settlements,
) -> Result<Terms<'a>, String> {
    let settled = settlements
        .person(&source.npc)
        .and_then(|(settlement, person)| Some((settlement, person.vendor.as_ref()?)));
    match (settled, source.markup, &source.buys) {
        (Some((settlement, terms)), None, None) => Ok(Terms {
            markup: terms.markup.value,
            buys: terms
                .buys
                .iter()
                .map(|(category, rate)| (category.clone(), rate.value))
                .collect(),
            origins: Some(&settlement.origins),
        }),
        (Some((settlement, _)), ..) => Err(format!(
            "{file}: {:?}'s markup and buys come from settlements/{}.json; the vendor file may not set them too",
            source.npc,
            settlement.name.to_lowercase().replace(' ', "-")
        )),
        (None, Some(markup), Some(buys)) => Ok(Terms {
            markup,
            buys: buys.0.clone(),
            origins: None,
        }),
        (None, ..) => Err(format!("{file}: a vendor names its markup and buys")),
    }
}

fn parse_vendor(
    file: &str,
    source: &str,
    catalog: &Catalog,
    npcs: &[Npc],
    settlements: &Settlements,
) -> Result<(NpcId, VendorStock), String> {
    let source: VendorSource =
        serde_json::from_str(source).map_err(|error| format!("{file}: {error}"))?;
    sources::version(source.version).map_err(|error| format!("{file}: {error}"))?;
    let mut named = npcs.iter().filter(|npc| npc.name == source.npc);
    let npc = match (named.next(), named.next()) {
        (Some(npc), None) => npc.id,
        _ => return Err(format!("{file}: no single NPC is named {:?}", source.npc)),
    };
    let Terms {
        markup,
        buys,
        origins,
    } = terms(file, &source, settlements)?;
    let offers = source
        .offers
        .into_iter()
        .map(|offer| {
            let item = catalog.named(&offer.item)?;
            if let Some(origins) = origins
                && !catalog
                    .origin(item)
                    .is_some_and(|origin| origins.iter().any(|carried| carried == origin))
            {
                return Err(format!(
                    "{file}: {:?} comes from {}, none of the origins its settlement carries ({})",
                    offer.item,
                    catalog.origin(item).unwrap_or("no origin"),
                    origins.join(", ")
                ));
            }
            let value = catalog.value(item).map_or(0, |value| value.copper);
            let price = match offer.price {
                Some(price) => price,
                // Rounded up, so a marked-up price never falls below value.
                None => u32::try_from((u64::from(value) * u64::from(markup)).div_ceil(100))
                    .map_err(|_| format!("{file}: {:?} costs too much", offer.item))?,
            };
            let materials = offer
                .materials
                .0
                .iter()
                .map(|(material, quantity)| Ok((catalog.named(material)?, *quantity)))
                .collect::<Result<Vec<_>, String>>()?;
            let limit = offer
                .limit
                .as_ref()
                .map(|limit| parse_limit(file, &offer.item, limit))
                .transpose()?;
            Ok(VendorOffer {
                item,
                price,
                // Parsed once into a process-wide static: a recipe's materials live as long.
                materials: materials.leak(),
                limit,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut rates = Vec::new();
    let mut default = None;
    for (category, rate) in buys {
        if category == "default" {
            default = Some(rate);
        } else {
            let category = ItemCategory::from_name(&category)
                .ok_or_else(|| format!("{file}: buys unknown category {category:?}"))?;
            rates.push((category, rate));
        }
    }
    let buys = BuyRates::new(&rates, default).map_err(|error| format!("{file}: {error}"))?;
    let stock = VendorStock::over(&offers, |id| catalog.template(id))
        .map_err(|error| format!("{file}: {error}"))?;
    Ok((npc, stock.buying(buys)))
}

fn parse_loot(
    family: &str,
    source: &str,
    templates: &[CreatureTemplate],
    catalog: &Catalog,
) -> Result<Vec<(CreatureTemplateId, LootTable)>, String> {
    let file = format!("loot/{family}.json");
    let source: LootSource =
        serde_json::from_str(source).map_err(|error| format!("{file}: {error}"))?;
    sources::version(source.version).map_err(|error| format!("{file}: {error}"))?;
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
                        item: catalog.named(&item)?,
                        quantity: quantity.unwrap_or([1, 1]),
                    }),
                    (None, Some(_)) => Err(format!(
                        "{file}: {:?}: a quantity without an item",
                        row.creature
                    )),
                })
                .collect::<Result<Vec<_>, String>>()?;
            let table = LootTable::over(row.copper, &outcomes, |id| catalog.template(id))
                .map_err(|error| format!("{file}: {:?}: {error}", row.creature))?;
            Ok((template.id, table))
        })
        .collect()
}

fn parse_economy(
    vendor_files: &[(&str, &str)],
    loot_files: &[(&str, &str)],
    templates: &[CreatureTemplate],
    npcs: &[Npc],
    catalog: &Catalog,
    settlements: &Settlements,
) -> Result<Economy, String> {
    let mut vendors: Vec<(NpcId, VendorStock)> = Vec::with_capacity(vendor_files.len());
    for (stem, source) in vendor_files {
        let (npc, stock) = parse_vendor(
            &format!("vendors/{stem}.json"),
            source,
            catalog,
            npcs,
            settlements,
        )?;
        if vendors.iter().any(|(id, _)| *id == npc) {
            return Err(format!(
                "vendors/{stem}.json: NPC {} has two files",
                npc.get()
            ));
        }
        vendors.push((npc, stock));
    }
    if let Some(trader) = settlements
        .people()
        .filter(|person| person.vendor.is_some())
        .find(|person| vendors.iter().all(|(id, _)| *id != person.npc))
    {
        return Err(format!(
            "{:?} trades in its settlement file but has no vendors/ file",
            trader.name
        ));
    }
    // Buying back for as much as a vendor sells would mint copper by trading in circles.
    for item in catalog.items() {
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
                catalog
                    .value(item.id)
                    .and_then(|value| stock.buys().price(value))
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
        for (template, table) in parse_loot(family, source, templates, catalog)? {
            if loot.iter().any(|(id, _)| *id == template) {
                return Err(format!(
                    "loot/{family}.json: creature {} has two tables",
                    template.get()
                ));
            }
            loot.push((template, table));
        }
    }
    if let Some(missing) = templates
        .iter()
        .filter(|template| template.prop().is_none())
        .find(|template| loot.iter().all(|(id, _)| *id != template.id))
    {
        return Err(format!("{:?} has no loot table", missing.name));
    }
    loot.sort_by_key(|(template, _)| *template);

    Ok(Economy { vendors, loot })
}

/// Greyhaven's economy, with every vendor its code refers to.
fn parse_greyhaven(
    vendor_files: &[(&str, &str)],
    loot_files: &[(&str, &str)],
    templates: &[CreatureTemplate],
    npcs: &[Npc],
    catalog: &Catalog,
    settlements: &Settlements,
) -> Result<Economy, String> {
    let economy = parse_economy(
        vendor_files,
        loot_files,
        templates,
        npcs,
        catalog,
        settlements,
    )?;
    if let Some(missing) = [STARTER_VENDOR, FENFORD_TRADER, SMITH]
        .into_iter()
        .find(|&npc| economy.stock(npc).is_none())
    {
        return Err(format!("named vendor NPC {} has no file", missing.get()));
    }
    Ok(economy)
}

/// Greyhaven's vendor files (#1591).
pub(crate) fn vendor_files() -> Vec<File> {
    vendor_files_in("greyhaven/vendors", &VENDORS)
}

/// Greyhaven's loot files (#1591).
pub(crate) fn loot_files() -> Vec<File> {
    loot_files_in("greyhaven/loot", &LOOT)
}

/// A zone's vendor files under `dir`.
pub(crate) fn vendor_files_in(dir: &str, files: &[(&'static str, &'static str)]) -> Vec<File> {
    File::dir(dir, "vendor", files, shape::<VendorSource>)
}

/// A zone's loot files under `dir`, one per creature family.
pub(crate) fn loot_files_in(dir: &str, files: &[(&'static str, &'static str)]) -> Vec<File> {
    File::dir(dir, "loot", files, shape::<LootSource>)
}

/// The economy of another zone's `vendors` and `loot` files, each a directory under `content/`
/// and its listing: its vendors set their own terms, and `templates` are the creatures whose
/// loot the zone's files hold.
pub(crate) fn load_in(
    sources: Sources,
    (vendor_dir, vendors): (&str, &[(&'static str, &'static str)]),
    (loot_dir, loot): (&str, &[(&'static str, &'static str)]),
    templates: &[CreatureTemplate],
    npcs: &[Npc],
    catalog: &Catalog,
) -> Result<Economy, String> {
    parse_economy(
        &sources.dir(vendor_dir, vendors),
        &sources.dir(loot_dir, loot),
        templates,
        npcs,
        catalog,
        &Settlements::default(),
    )
}

/// The economy of `sources`: its loot resolved against `templates`, its vendors against `npcs`
/// and both against the item `catalog`.
pub(crate) fn load(
    sources: Sources,
    templates: &[CreatureTemplate],
    npcs: &[Npc],
    catalog: &Catalog,
    settlements: &Settlements,
) -> Result<Economy, String> {
    parse_greyhaven(
        &sources.dir("greyhaven/vendors", &VENDORS),
        &sources.dir("greyhaven/loot", &LOOT),
        templates,
        npcs,
        catalog,
        settlements,
    )
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![
        ("vendor", schemars::schema_for!(VendorSource)),
        ("loot", schemars::schema_for!(LootSource)),
    ]
}

static ECONOMY: LazyLock<Economy> = LazyLock::new(|| {
    load(
        sources::active(),
        &super::units::creature_templates(),
        &super::units::npcs(),
        super::items::committed(),
        super::settlement_model::committed(),
    )
    .expect("committed Greyhaven economy is valid")
});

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

impl Economy {
    /// Every vendor's stock in file order and every creature's loot table, as a zone binds them.
    pub(crate) fn into_parts(
        self,
    ) -> (
        Vec<(NpcId, VendorStock)>,
        Vec<(CreatureTemplateId, LootTable)>,
    ) {
        (self.vendors, self.loot)
    }

    /// NPC `npc`'s stock, if it is a vendor.
    pub(crate) fn stock(&self, npc: NpcId) -> Option<&VendorStock> {
        self.vendors
            .iter()
            .find(|(id, _)| *id == npc)
            .map(|(_, stock)| stock)
    }
}

fn stock_of(npc: NpcId) -> VendorStock {
    ECONOMY
        .stock(npc)
        .cloned()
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

#[cfg(test)]
mod tests {
    use super::super::files::with;
    use super::*;
    use mmorpg_core::{
        BOAR_HIDE, BOAR_TUSK, HOLLOWPINE_BOAR_SPEAR, IRON_ORE, ItemId, item_catalog, item_value,
    };
    use std::collections::BTreeMap;

    /// [`parse_greyhaven`] over the committed creatures, NPCs, items and settlements.
    fn parse_with(vendors: &[(&str, &str)], loot: &[(&str, &str)]) -> Result<Economy, String> {
        parse_within(vendors, loot, super::super::settlement_model::committed())
    }

    /// [`parse_greyhaven`] over the committed creatures, NPCs and items and `settlements`.
    fn parse_within(
        vendors: &[(&str, &str)],
        loot: &[(&str, &str)],
        settlements: &Settlements,
    ) -> Result<Economy, String> {
        parse_greyhaven(
            vendors,
            loot,
            &super::super::units::creature_templates(),
            &super::super::units::npcs(),
            super::super::items::committed(),
            settlements,
        )
    }

    #[test]
    fn every_catalog_item_is_valued_and_only_quest_items_are_worth_nothing() {
        crate::install();
        for item in item_catalog() {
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
        // Each item file is one category.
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
        // Bram at value with the dagger's override; Maren a quarter over, rounded up, at
        // Fenford's markup (#1655): smoked eel, crayfish tails and netting twine.
        let bram = starter_vendor_stock();
        assert_eq!(bram.offer(0).map(|offer| offer.price), Some(4));
        assert_eq!(bram.offer(1).map(|offer| offer.price), Some(12));
        let maren = fenford_trader_stock();
        let prices: Vec<u32> = maren.offers().iter().map(|offer| offer.price).collect();
        assert_eq!(prices, [5, 3, 4]);
    }

    /// Most offers sell without limit; Maren's smoked eel comes five per character an hour (#1655)
    /// and the smith racks two of each great weapon every half hour for everyone (#1589).
    #[test]
    fn a_few_rare_offers_are_limited() {
        let minutes = |minutes: u32| minutes * 60 * u32::from(mmorpg_core::TICK_HZ);
        let limits = |stock: VendorStock| -> Vec<_> {
            stock.offers().iter().map(|offer| offer.limit).collect()
        };
        assert!(limits(starter_vendor_stock()).iter().all(Option::is_none));
        let hourly = Some(OfferLimit {
            scope: LimitScope::PerPlayer,
            count: 5,
            refill_ticks: minutes(60),
        });
        assert_eq!(limits(fenford_trader_stock()), [hourly, None, None]);
        let racked = Some(OfferLimit {
            scope: LimitScope::Global,
            count: 2,
            refill_ticks: minutes(30),
        });
        assert_eq!(
            limits(smith_stock()),
            [None, racked, racked, racked, racked]
        );
    }

    #[test]
    fn vendors_buy_back_by_category_at_their_own_rates() {
        crate::install();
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
        // Vendor files on their own: Maren as a vendor outside any migrated settlement.
        let alone = Settlements::default();
        let refused =
            |vendors: &[(&str, &str)]| parse_within(vendors, &LOOT, &alone).err().expect("refused");
        let unknown_npc = r#"{"version": 1, "npc": "Nobody", "note": "", "markup": 100,
            "offers": [{"item": "Worn Boots"}], "buys": {}}"#;
        assert!(
            refused(&with(&VENDORS, "trader-maren", unknown_npc)).contains("\"Nobody\""),
            "an unknown NPC"
        );
        let unknown_item = r#"{"version": 1, "npc": "Trader Maren", "note": "", "markup": 100,
            "offers": [{"item": "Golden Spoon"}], "buys": {}}"#;
        assert!(refused(&with(&VENDORS, "trader-maren", unknown_item)).contains("Golden Spoon"));
        let quest_buyer = r#"{"version": 1, "npc": "Trader Maren", "note": "", "markup": 100,
            "offers": [{"item": "Worn Boots"}], "buys": {"quest": 10}}"#;
        assert!(refused(&with(&VENDORS, "trader-maren", quest_buyer)).contains("quest"));
        // Paying back the full value of boots Bram sells at value would mint copper.
        let circular = r#"{"version": 1, "npc": "Trader Maren", "note": "", "markup": 100,
            "offers": [{"item": "Worn Boots"}], "buys": {"armour": 100}}"#;
        assert!(refused(&with(&VENDORS, "trader-maren", circular)).contains("bought back"));
        // The named vendor handles must stay bound.
        let elsewhere = r#"{"version": 1, "npc": "Innkeeper Bram Tolliver", "note": "",
            "markup": 100, "offers": [{"item": "Worn Boots"}], "buys": {}}"#;
        assert!(refused(&with(&VENDORS, "trader-maren", elsewhere)).contains("two files"));
        // A limit names exactly one scope and a count and period the rules allow (#1589).
        for (limit, says) in [
            (r#"{"refill_minutes": 60}"#, "exactly one"),
            (
                r#"{"per_player": 1, "global": 1, "refill_minutes": 60}"#,
                "exactly one",
            ),
            (r#"{"global": 0, "refill_minutes": 60}"#, "limit allows"),
            (r#"{"per_player": 1, "refill_minutes": 0}"#, "limit allows"),
            (
                r#"{"per_player": 1, "refill_minutes": 20000}"#,
                "limit allows",
            ),
            (r#"{"per_player": 1, "refill_hours": 1}"#, "refill_hours"),
        ] {
            let source = format!(
                r#"{{"version": 1, "npc": "Trader Maren", "note": "", "markup": 100,
                "offers": [{{"item": "Worn Boots", "limit": {limit}}}], "buys": {{}}}}"#
            );
            let source: &'static str = source.leak();
            let error = refused(&with(&VENDORS, "trader-maren", source));
            assert!(error.contains(says), "{limit}: {error}");
        }

        let wrong_family = [(
            "wolf",
            r#"{"version": 1, "tables": [
            {"creature": "Young Boar", "copper": [0, 0], "outcomes": [{"weight": 1}]}]}"#,
        )];
        assert!(
            parse_with(&VENDORS, &wrong_family)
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
            parse_with(&VENDORS, &unknown_creature)
                .err()
                .expect("refused")
                .contains("Dire Wolf")
        );
        // Dropping a family's file leaves its creatures without loot.
        assert!(
            parse_with(&VENDORS, &LOOT[1..])
                .err()
                .expect("refused")
                .contains("no loot table")
        );
    }
}
