//! Vendor rules (#67): a vendor's immutable stock of copper-priced offers, what it pays for each
//! item category it buys back (#1558), and the atomic purchase and sale settlement. Content
//! authors item values ([`item_value`]), each vendor's offers and buy-back rates and binds which
//! NPCs trade (`content/greyhaven/vendors/`, `content/greyhaven/items/`); the zone
//! owns eligibility, revisions and the commit point.

use std::{error::Error, fmt};

use crate::{
    EntityRef, ErrorCode, Inventory, InventoryError, ItemId, ItemTemplate, NpcId, NpcRole,
    PlayerId, ZoneError, ZoneSimulation, item_template, item_value,
};

/// Inclusive horizontal (XZ) distance from a vendor's feet to the player (5 m).
pub const VENDOR_REACH_UNITS: i32 = 500;

/// What kind of goods an item is, for vendors' buy-back rates (#1558). Quest items are never
/// bought back: accepting, selling and abandoning a quest must not mint copper.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub enum ItemCategory {
    Weapon,
    Armour,
    /// Furs, pelts, hides and scales.
    Pelt,
    Ore,
    /// Food and supplies.
    Provisions,
    /// Tusks, relics, papers and other oddments.
    Trophy,
    Quest,
}

impl ItemCategory {
    pub const ALL: [Self; 7] = [
        Self::Weapon,
        Self::Armour,
        Self::Pelt,
        Self::Ore,
        Self::Provisions,
        Self::Trophy,
        Self::Quest,
    ];

    /// The name content authors use.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Armour => "armour",
            Self::Pelt => "pelt",
            Self::Ore => "ore",
            Self::Provisions => "provisions",
            Self::Trophy => "trophy",
            Self::Quest => "quest",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.name() == name)
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// What one unit of a catalog item is worth: the list price vendors mark up from and buy back a
/// share of. A quest item is worth nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemValue {
    pub copper: u32,
    pub category: ItemCategory,
}

/// The highest buy-back rate: a vendor never pays more than an item is worth.
pub const MAX_BUY_RATE_PERCENT: u16 = 100;

/// What a vendor pays per item category, in percent of an item's value; zero refuses the
/// category. Quest items are always refused.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BuyRates {
    percent: [u16; ItemCategory::ALL.len()],
}

impl BuyRates {
    /// A vendor that buys nothing back.
    pub const NONE: Self = Self {
        percent: [0; ItemCategory::ALL.len()],
    };

    /// `rates` per named category, every other category at `default` (zero when `None`).
    pub fn new(
        rates: &[(ItemCategory, u16)],
        default: Option<u16>,
    ) -> Result<Self, VendorStockError> {
        let mut percent = [default.unwrap_or(0); ItemCategory::ALL.len()];
        percent[ItemCategory::Quest.index()] = 0;
        for (at, &(category, rate)) in rates.iter().enumerate() {
            if category == ItemCategory::Quest && rate != 0
                || rates[..at].iter().any(|other| other.0 == category)
            {
                return Err(VendorStockError::InvalidBuyRates);
            }
            percent[category.index()] = rate;
        }
        if percent.iter().any(|&rate| rate > MAX_BUY_RATE_PERCENT) {
            return Err(VendorStockError::InvalidBuyRates);
        }
        Ok(Self { percent })
    }

    /// The share of value paid for `category`, in percent; zero when refused.
    #[must_use]
    pub const fn percent(&self, category: ItemCategory) -> u16 {
        self.percent[category.index()]
    }

    /// Copper paid for one unit worth `value`: `floor(copper × rate / 100)`, at least one when the
    /// category is bought; `None` when it is refused or the item is worth nothing.
    #[must_use]
    pub fn price(&self, value: ItemValue) -> Option<u32> {
        let rate = self.percent(value.category);
        if rate == 0 || value.copper == 0 {
            return None;
        }
        let price = u64::from(value.copper) * u64::from(rate) / 100;
        Some(u32::try_from(price).unwrap_or(u32::MAX).max(1))
    }
}

/// One item a vendor sells, at `price` copper per unit. A smith's recipe (#917) also takes
/// `materials` from the bag for each unit it makes; a plain offer takes none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VendorOffer {
    pub item: ItemId,
    pub price: u32,
    /// `(item, quantity)` consumed per unit, in authored order; empty for a plain offer.
    pub materials: &'static [(ItemId, u16)],
}

/// What one vendor trades: one or more offers of distinct catalog items with nonzero prices, in
/// authored order (the offer index is the wire identity), and what it pays for each item
/// category it buys back.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VendorStock {
    offers: Vec<VendorOffer>,
    buys: BuyRates,
}

impl VendorStock {
    /// A stock that buys nothing back; [`Self::buying`] adds the rates.
    pub fn new(offers: &[VendorOffer]) -> Result<Self, VendorStockError> {
        Self::over(offers, item_template)
    }

    /// [`Self::new`] over the item catalog `template` looks items up in, which loading passes
    /// when it checks content other than the zone's (#1591).
    pub(crate) fn over<'a>(
        offers: &[VendorOffer],
        template: impl Fn(ItemId) -> Option<&'a ItemTemplate>,
    ) -> Result<Self, VendorStockError> {
        if offers.is_empty() || u32::try_from(offers.len()).is_err() {
            return Err(VendorStockError::OfferCount);
        }
        for (index, offer) in offers.iter().enumerate() {
            if template(offer.item).is_none() {
                return Err(VendorStockError::UnknownItem);
            }
            if offer.price == 0 {
                return Err(VendorStockError::FreeOffer);
            }
            if offers[..index].iter().any(|other| other.item == offer.item) {
                return Err(VendorStockError::DuplicateItem);
            }
            if offer
                .materials
                .iter()
                .enumerate()
                .any(|(at, &(item, quantity))| {
                    quantity == 0
                        || item == offer.item
                        || template(item).is_none_or(|template| template.max_stack < quantity)
                        || offer.materials[..at].iter().any(|other| other.0 == item)
                })
            {
                return Err(VendorStockError::InvalidMaterials);
            }
        }
        Ok(Self {
            offers: offers.to_vec(),
            buys: BuyRates::NONE,
        })
    }

    /// This stock, buying back at `buys`.
    #[must_use]
    pub fn buying(self, buys: BuyRates) -> Self {
        Self { buys, ..self }
    }

    #[must_use]
    pub fn offers(&self) -> &[VendorOffer] {
        &self.offers
    }

    #[must_use]
    pub fn offer(&self, index: u32) -> Option<VendorOffer> {
        self.offers.get(usize::try_from(index).ok()?).copied()
    }

    /// What this vendor pays per item category.
    #[must_use]
    pub const fn buys(&self) -> &BuyRates {
        &self.buys
    }

    /// Copper this vendor pays for one unit of `item`; `None` when it refuses the item: a quest
    /// item, an unknown one or a category it does not buy.
    #[must_use]
    pub fn sale_price(&self, item: ItemId) -> Option<u32> {
        self.buys.price(item_value(item)?)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VendorStockError {
    OfferCount,
    UnknownItem,
    FreeOffer,
    DuplicateItem,
    InvalidMaterials,
    InvalidBuyRates,
}

impl fmt::Display for VendorStockError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::OfferCount => "a vendor offers one to eight items",
            Self::UnknownItem => "a vendor offer names an unknown item",
            Self::FreeOffer => "a vendor offer has no price",
            Self::DuplicateItem => "a vendor offers an item twice",
            Self::InvalidMaterials => "a recipe's materials are invalid",
            Self::InvalidBuyRates => {
                "buy-back rates name a category twice, exceed 100% or buy quest items"
            }
        })
    }
}

impl Error for VendorStockError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VendorTradeError {
    /// The copper balance does not cover the price.
    NotEnoughMoney,
    /// Crediting the sale would overflow the copper balance.
    MoneyOverflow,
    /// This vendor does not buy the item: a quest's supply or lent arms (#1019), which no vendor
    /// buys, or a category this vendor refuses (#1558).
    NotSellable,
    Inventory(InventoryError),
}

impl fmt::Display for VendorTradeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotEnoughMoney => formatter.write_str("not enough copper"),
            Self::MoneyOverflow => formatter.write_str("the sale would overflow copper"),
            Self::NotSellable => formatter.write_str("this vendor does not buy that item"),
            Self::Inventory(error) => error.fmt(formatter),
        }
    }
}

impl Error for VendorTradeError {}

/// Buys `quantity` units of one offer: the full price and every material must be covered and
/// the full quantity must fit once the materials are taken, or bag and copper stay unchanged.
pub fn settle_purchase(
    inventory: &mut Inventory,
    copper: &mut u32,
    offer: VendorOffer,
    quantity: u16,
) -> Result<(), VendorTradeError> {
    if quantity == 0 {
        return Err(VendorTradeError::Inventory(InventoryError::InvalidQuantity));
    }
    let cost = u64::from(offer.price) * u64::from(quantity);
    let balance = u64::from(*copper)
        .checked_sub(cost)
        .ok_or(VendorTradeError::NotEnoughMoney)?;
    let mut bag = inventory.clone();
    for &(item, each) in offer.materials {
        let needed = each
            .checked_mul(quantity)
            .ok_or(VendorTradeError::Inventory(InventoryError::InvalidQuantity))?;
        bag.remove_item(item, needed)
            .map_err(VendorTradeError::Inventory)?;
    }
    bag.insert(offer.item, quantity)
        .map_err(VendorTradeError::Inventory)?;
    *inventory = bag;
    *copper = u32::try_from(balance).map_err(|_| VendorTradeError::MoneyOverflow)?;
    Ok(())
}

/// Sells `quantity` units from one bag slot to a vendor buying back at `buys`
/// ([`BuyRates::price`] of the item's [`item_value`] per unit). An item the vendor refuses is
/// refused, and overflow refuses rather than saturating, leaving bag and copper unchanged.
pub fn settle_sale(
    inventory: &mut Inventory,
    copper: &mut u32,
    slot: usize,
    quantity: u16,
    buys: &BuyRates,
) -> Result<(), VendorTradeError> {
    let mut bag = inventory.clone();
    let sold = bag
        .remove(slot, quantity)
        .map_err(VendorTradeError::Inventory)?;
    let each = item_value(sold.item())
        .and_then(|value| buys.price(value))
        .ok_or(VendorTradeError::NotSellable)?;
    let value = u64::from(each) * u64::from(sold.quantity());
    let balance =
        u32::try_from(u64::from(*copper) + value).map_err(|_| VendorTradeError::MoneyOverflow)?;
    *inventory = bag;
    *copper = balance;
    Ok(())
}

/// A buy or sell request at one vendor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Trade {
    Buy { offer: u32, quantity: u16 },
    Sell { bag_slot: u8, quantity: u16 },
}

impl ZoneSimulation {
    /// Tick step 1 of `BuyItem` and `SellItem` for a living player: checks
    /// the vendor and reach, stages bag and copper, preflights the bag
    /// revision, then commits both. Refusals change nothing.
    pub(crate) fn trade(
        &mut self,
        player_id: PlayerId,
        npc: NpcId,
        trade: Trade,
    ) -> Result<Option<(ErrorCode, Option<EntityRef>)>, ZoneError> {
        let target = Some(EntityRef::Npc(npc));
        let refuse = |code| Ok(Some((code, target)));
        let Some(vendor) = self
            .content
            .npc(npc)
            .filter(|npc| npc.role == NpcRole::Vendor)
        else {
            return refuse(ErrorCode::InvalidVendor);
        };
        if self.npc_feet(vendor.id).is_none() {
            return refuse(ErrorCode::InvalidVendor);
        }
        let Some(stock) = self.content.vendor_stock(npc) else {
            return refuse(ErrorCode::InvalidVendor);
        };
        // This vendor's own buy-back rates price a sale (#1558).
        let buys = *stock.buys();
        let offer = match trade {
            Trade::Buy { offer, .. } => match stock.offer(offer) {
                Some(offer) => Some(offer),
                None => return refuse(ErrorCode::InvalidVendor),
            },
            Trade::Sell { .. } => None,
        };
        if !self.npc_within_reach(player_id, npc, VENDOR_REACH_UNITS)? {
            return refuse(ErrorCode::OutOfRange);
        }
        if !self.vendor_open(npc) {
            return refuse(ErrorCode::VendorClosed);
        }
        let player = self
            .players
            .get_mut(&player_id)
            .ok_or_else(|| ZoneError::new("trading player is absent"))?;
        let (mut bag, mut copper) = (player.inventory.clone(), player.copper);
        let settled = match (trade, offer) {
            (Trade::Buy { quantity, .. }, Some(offer)) => {
                settle_purchase(&mut bag, &mut copper, offer, quantity)
            }
            (Trade::Sell { bag_slot, quantity }, _) => settle_sale(
                &mut bag,
                &mut copper,
                usize::from(bag_slot),
                quantity,
                &buys,
            ),
            (Trade::Buy { .. }, None) => return refuse(ErrorCode::InvalidVendor),
        };
        let code = match settled {
            Err(VendorTradeError::NotEnoughMoney) => Some(ErrorCode::NotEnoughMoney),
            Err(VendorTradeError::Inventory(InventoryError::InsufficientItems))
                if matches!(trade, Trade::Buy { .. }) =>
            {
                Some(ErrorCode::MissingMaterials)
            }
            Err(VendorTradeError::MoneyOverflow) => Some(ErrorCode::MoneyOverflow),
            Err(VendorTradeError::NotSellable) => Some(ErrorCode::NotSellable),
            Err(VendorTradeError::Inventory(InventoryError::NoCapacity)) => {
                Some(ErrorCode::InventoryFull)
            }
            Err(VendorTradeError::Inventory(_)) => Some(ErrorCode::InvalidInventoryMove),
            Ok(()) => match player.commit_bag(bag, None) {
                Err(code) => Some(code),
                Ok(()) => {
                    player.copper = copper;
                    None
                }
            },
        };
        Ok(code.map(|code| (code, target)))
    }
}
