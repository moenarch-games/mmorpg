//! Greyhaven Vale's economy (#1558): each creature's loot table, the copper any vendor pays per
//! catalog item and each vendor NPC's stock, authored in `content/greyhaven/economy.json` and
//! parsed once. [`LootTable::new`] and [`VendorStock::new`] stay the only validation of the
//! tables; loading resolves the creature and item names and checks each named vendor exists.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::{
    CreatureTemplateId, ITEM_CATALOG, ItemId, LootOutcome, LootTable, NpcId, VendorOffer,
    VendorStock,
};

/// Innkeeper Bram Tolliver, who sells the starter stock.
pub const STARTER_VENDOR: NpcId = NpcId::new(3);
/// Trader Maren at Fenford (#826).
pub const FENFORD_TRADER: NpcId = NpcId::new(42);
/// Smith Wulfric Hale at the Outpost smithy, who makes the boar-spear (#917).
pub const SMITH: NpcId = NpcId::new(43);

const ECONOMY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/economy.json"
));

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EconomySource {
    version: u32,
    #[serde(rename = "note")]
    _note: serde::de::IgnoredAny,
    loot: Vec<LootSource>,
    sell_prices: Vec<SellPriceSource>,
    vendors: Vec<VendorSource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LootSource {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SellPriceSource {
    item: String,
    #[serde(default, rename = "note")]
    _note: serde::de::IgnoredAny,
    copper: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VendorSource {
    npc: u32,
    #[serde(default, rename = "note")]
    _note: serde::de::IgnoredAny,
    offers: Vec<OfferSource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfferSource {
    item: String,
    price: u32,
    #[serde(default)]
    materials: Vec<MaterialSource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialSource {
    item: String,
    quantity: u16,
}

struct Economy {
    loot: Vec<(CreatureTemplateId, LootTable)>,
    /// Indexed by item ID; zero for an item no vendor buys.
    sell_prices: Vec<u32>,
    vendors: Vec<(NpcId, VendorStock)>,
}

fn item_named(name: &str) -> Result<ItemId, String> {
    ITEM_CATALOG
        .iter()
        .find(|item| item.name == name)
        .map(|item| item.id)
        .ok_or_else(|| format!("unknown item {name:?}"))
}

fn parse_economy(source: &str) -> Result<Economy, String> {
    let source: EconomySource = serde_json::from_str(source).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown economy version {}", source.version));
    }

    let templates = super::units::creature_templates();
    let mut loot = Vec::with_capacity(source.loot.len());
    for row in source.loot {
        let template = templates
            .iter()
            .find(|template| template.name == row.creature)
            .ok_or_else(|| format!("loot names unknown creature {:?}", row.creature))?
            .id;
        if loot.iter().any(|(id, _)| *id == template) {
            return Err(format!("{:?} has two loot tables", row.creature));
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
                (None, Some(_)) => Err(format!("{:?}: a quantity without an item", row.creature)),
            })
            .collect::<Result<Vec<_>, String>>()?;
        let table = LootTable::new(row.copper, &outcomes)
            .map_err(|error| format!("{:?}: {error}", row.creature))?;
        loot.push((template, table));
    }

    let mut sell_prices = vec![
        0;
        ITEM_CATALOG
            .iter()
            .map(|item| item.id.get())
            .max()
            .unwrap_or(0) as usize
            + 1
    ];
    for row in source.sell_prices {
        let item = item_named(&row.item)?;
        let price = &mut sell_prices[item.get() as usize];
        if *price != 0 || row.copper == 0 {
            return Err(format!("{:?}: one positive sell price per item", row.item));
        }
        *price = row.copper;
    }

    let mut vendors = Vec::with_capacity(source.vendors.len());
    for row in source.vendors {
        let npc = NpcId::new(row.npc);
        if vendors.iter().any(|(id, _)| *id == npc) {
            return Err(format!("vendor npc {} appears twice", row.npc));
        }
        let offers = row
            .offers
            .into_iter()
            .map(|offer| {
                let materials = offer
                    .materials
                    .iter()
                    .map(|material| Ok((item_named(&material.item)?, material.quantity)))
                    .collect::<Result<Vec<_>, String>>()?;
                Ok(VendorOffer {
                    item: item_named(&offer.item)?,
                    price: offer.price,
                    // Parsed once into a process-wide static: a recipe's materials live as long.
                    materials: materials.leak(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let stock = VendorStock::new(&offers)
            .map_err(|error| format!("vendor npc {}: {error}", row.npc))?;
        vendors.push((npc, stock));
    }
    let bound: BTreeSet<_> = vendors.iter().map(|(npc, _)| *npc).collect();
    if let Some(missing) = [STARTER_VENDOR, FENFORD_TRADER, SMITH]
        .into_iter()
        .find(|npc| !bound.contains(npc))
    {
        return Err(format!("named vendor npc {} has no stock", missing.get()));
    }

    Ok(Economy {
        loot,
        sell_prices,
        vendors,
    })
}

static ECONOMY_TABLES: LazyLock<Economy> =
    LazyLock::new(|| parse_economy(ECONOMY).expect("committed Greyhaven economy is valid"));

/// The loot table of a creature template; unknown templates have none, and callers must not
/// substitute another reward.
#[must_use]
pub fn loot_table(template: CreatureTemplateId) -> Option<&'static LootTable> {
    ECONOMY_TABLES
        .loot
        .iter()
        .find(|(id, _)| *id == template)
        .map(|(_, table)| table)
}

/// Copper any vendor pays for one unit of a catalog item; zero for unknown items. Every catalog
/// item is sellable except the quest supplies, lent trial arms, the rubbing, the locket, the bait,
/// the snare, the barrow's torc, the signal tinder, the order pouch, the rope block, the
/// smuggler's token, the crayfish lure and Westmere's weight, lure, sketch and hook (#1019, items
/// 36 to 55): a vendor refuses those, so accepting, selling and abandoning a quest never mints
/// copper.
#[must_use]
pub fn sell_price(item: ItemId) -> u32 {
    usize::try_from(item.get())
        .ok()
        .and_then(|index| ECONOMY_TABLES.sell_prices.get(index))
        .copied()
        .unwrap_or(0)
}

/// Every vendor NPC's stock, in authored order.
pub(crate) fn vendors() -> Vec<(NpcId, VendorStock)> {
    ECONOMY_TABLES.vendors.clone()
}

fn stock_of(npc: NpcId) -> VendorStock {
    ECONOMY_TABLES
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_item_but_the_quest_supplies_is_sellable_and_every_offer_costs_more() {
        for item in ITEM_CATALOG {
            // The quest supplies, lent trial arms, the rubbing, the locket, the bait, the snare,
            // the barrow's torc, the signal tinder, the order pouch, the rope block, the
            // smuggler's token, the crayfish lure and Westmere's four (#1019) are worth nothing
            // to a vendor.
            let supply = (36..=55).contains(&item.id.get());
            assert_eq!(sell_price(item.id) == 0, supply, "{}", item.name);
        }
        assert_eq!(sell_price(ItemId::new(0)), 0);
        assert_eq!(sell_price(ItemId::new(99)), 0);
        for offer in starter_vendor_stock()
            .offers()
            .iter()
            .chain(fenford_trader_stock().offers())
        {
            assert!(offer.price > sell_price(offer.item));
        }
    }

    #[test]
    fn the_smiths_boar_spear_takes_ore_hides_and_tusks() {
        let spear = smith_stock().offer(0).expect("the smith's first offer");
        assert_eq!(spear.item, crate::HOLLOWPINE_BOAR_SPEAR);
        assert_eq!(
            spear.materials,
            [
                (crate::IRON_ORE, 4),
                (crate::BOAR_HIDE, 2),
                (crate::BOAR_TUSK, 2)
            ]
        );
    }
}
