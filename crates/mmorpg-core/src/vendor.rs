//! Vendor rules (#67): a vendor's immutable stock of copper-priced offers, what it pays for each
//! item category it buys back (#1558), and the atomic purchase and sale settlement. Content
//! authors item values ([`item_value`]), each vendor's offers and buy-back rates and binds which
//! NPCs trade (`content/greyhaven/vendors/`, `content/greyhaven/items/`); the zone
//! owns eligibility, revisions and the commit point.

use std::collections::BTreeMap;
use std::{error::Error, fmt};

use crate::{
    CharacterId, EntityRef, ErrorCode, Inventory, InventoryError, ItemId, ItemTemplate, NpcId,
    NpcRole, PlayerId, TICK_HZ, ZoneError, ZoneSimulation, item_template, item_value,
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
    /// How many one refill period allows (#1589); `None`, the default, sells without limit.
    pub limit: Option<OfferLimit>,
}

/// Who a limited offer counts against (#1589).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LimitScope {
    /// Each character may buy up to the count per refill period.
    PerPlayer,
    /// The vendor holds the count for everyone in the zone.
    Global,
}

impl LimitScope {
    /// Its code in the content revision and on the wire.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::PerPlayer => 1,
            Self::Global => 2,
        }
    }
}

/// The most one limited offer allows per refill period (#1589).
pub const MAX_OFFER_LIMIT: u16 = 999;
/// The longest refill period: one week of zone ticks (#1589).
pub const MAX_REFILL_TICKS: u32 = 7 * 24 * 60 * 60 * TICK_HZ as u32;
/// The most limited offers one zone's vendors carry, so every one fits a viewer's records
/// sheet (#1589).
pub const MAX_LIMITED_OFFERS: usize = 32;
/// The most purchase counts a zone remembers at once (#1589): a buy that would need another
/// once the spent ones are dropped is refused as sold out.
pub const MAX_VENDOR_SALES: usize = 4096;

/// A limited offer (#1589): `count` units per refill period of `refill_ticks`. Periods follow
/// the zone clock, `tick / refill_ticks`, so every offer refills on the same boundaries for
/// everyone and refill is computed on access, never ticked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OfferLimit {
    pub scope: LimitScope,
    pub count: u16,
    pub refill_ticks: u32,
}

impl OfferLimit {
    /// The refill period `tick` falls in.
    #[must_use]
    pub const fn window(&self, tick: u64) -> u64 {
        tick / self.refill_ticks as u64
    }

    /// The first tick of the period after `tick`'s: when the offer is full again.
    #[must_use]
    pub const fn refills_at(&self, tick: u64) -> u64 {
        (self.window(tick) + 1).saturating_mul(self.refill_ticks as u64)
    }

    const fn valid(&self) -> bool {
        self.count > 0
            && self.count <= MAX_OFFER_LIMIT
            && self.refill_ticks > 0
            && self.refill_ticks <= MAX_REFILL_TICKS
    }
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
            if offer.limit.is_some_and(|limit| !limit.valid()) {
                return Err(VendorStockError::InvalidLimit);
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
    InvalidLimit,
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
            Self::InvalidLimit => {
                "an offer's limit allows 1 to 999 per refill period of up to a week"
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
        // A limited offer (#1589) refuses what its refill period has left no room for.
        let limited = match (trade, offer) {
            (
                Trade::Buy {
                    offer: index,
                    quantity,
                },
                Some(VendorOffer {
                    limit: Some(limit), ..
                }),
            ) => {
                let key = SaleKey {
                    buyer: match limit.scope {
                        LimitScope::Global => None,
                        LimitScope::PerPlayer => Some(self.buyer(player_id)?),
                    },
                    npc,
                    offer: index,
                };
                if let Some(code) = self.limit_refusal(&key, limit, quantity) {
                    return refuse(code);
                }
                Some((key, limit, quantity))
            }
            _ => None,
        };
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
        // Counted in the same step the bag and copper commit in, so a sale and its count never
        // part (#1589).
        if code.is_none()
            && let Some((key, limit, quantity)) = limited
        {
            self.record_sale(key, limit, quantity);
        }
        Ok(code.map(|code| (code, target)))
    }

    /// Who a per-player count belongs to (#1589).
    fn buyer(&self, player_id: PlayerId) -> Result<Buyer, ZoneError> {
        let player = self
            .players
            .get(&player_id)
            .ok_or_else(|| ZoneError::new("trading player is absent"))?;
        Ok(player
            .character
            .clone()
            .map_or(Buyer::Session(player_id), Buyer::Character))
    }

    /// Units of a limited offer taken in the refill period `tick` falls in: a count from an
    /// earlier period is spent, so refill is computed on access (#1589).
    fn sold_this_period(&self, key: &SaleKey, limit: OfferLimit) -> u16 {
        self.vendor_sales
            .get(key)
            .filter(|count| count.window == limit.window(self.tick))
            .map_or(0, |count| count.sold)
    }

    fn limit_refusal(&self, key: &SaleKey, limit: OfferLimit, quantity: u16) -> Option<ErrorCode> {
        let over = u32::from(self.sold_this_period(key, limit)) + u32::from(quantity)
            > u32::from(limit.count);
        let full = !self.vendor_sales.contains_key(key)
            && self.vendor_sales.len() >= MAX_VENDOR_SALES
            && self.live_sales() >= MAX_VENDOR_SALES;
        match (over || full, limit.scope) {
            (false, _) => None,
            (true, LimitScope::Global) => Some(ErrorCode::SoldOut),
            (true, LimitScope::PerPlayer) => Some(ErrorCode::PurchaseLimit),
        }
    }

    /// The limit content gives `key`'s offer, if it still has one.
    fn sale_limit(&self, key: &SaleKey) -> Option<OfferLimit> {
        self.content.vendor_stock(key.npc)?.offer(key.offer)?.limit
    }

    fn live_sales(&self) -> usize {
        self.vendor_sales
            .iter()
            .filter(|(key, count)| {
                self.sale_limit(key)
                    .is_some_and(|limit| count.window == limit.window(self.tick))
            })
            .count()
    }

    /// Counts `quantity` more units of a limited offer this period, dropping every count an
    /// earlier period left (#1589). Runs only on a limited sale, never per tick.
    fn record_sale(&mut self, key: SaleKey, limit: OfferLimit, quantity: u16) {
        let window = limit.window(self.tick);
        let sold = self.sold_this_period(&key, limit).saturating_add(quantity);
        let spent: Vec<SaleKey> = self
            .vendor_sales
            .iter()
            .filter(|(key, count)| {
                self.sale_limit(key)
                    .is_none_or(|limit| count.window != limit.window(self.tick))
            })
            .map(|(key, _)| key.clone())
            .collect();
        let sales = &mut *self.vendor_sales;
        for key in &spent {
            sales.remove(key);
        }
        sales.insert(key, SaleCount { window, sold });
    }

    /// The canonical purchase counts (#1589), in key order.
    pub(crate) fn canonical_vendor_sales(&self) -> Vec<VendorSale> {
        self.vendor_sales
            .iter()
            .map(|(key, count)| VendorSale {
                npc: key.npc,
                offer: key.offer,
                buyer: key.buyer.clone(),
                window: count.window,
                sold: count.sold,
            })
            .collect()
    }

    /// Restores the purchase counts of a snapshot taken at `tick`: each names a limited offer
    /// of this content, a buyer exactly for a per-player one, a period no later than `tick`'s
    /// and a count within the limit, once (#1589).
    pub(crate) fn restore_vendor_sales(
        &mut self,
        sales: &[VendorSale],
        tick: u64,
    ) -> Result<(), ZoneError> {
        if sales.len() > MAX_VENDOR_SALES {
            return Err(ZoneError::new(
                "snapshot purchase counts exceed their capacity",
            ));
        }
        let mut restored = BTreeMap::new();
        for sale in sales {
            let key = SaleKey {
                buyer: sale.buyer.clone(),
                npc: sale.npc,
                offer: sale.offer,
            };
            let valid = self.sale_limit(&key).is_some_and(|limit| {
                (limit.scope == LimitScope::PerPlayer) == sale.buyer.is_some()
                    && sale.window <= limit.window(tick)
                    && sale.sold > 0
                    && sale.sold <= limit.count
            });
            let count = SaleCount {
                window: sale.window,
                sold: sale.sold,
            };
            if !valid || restored.insert(key, count).is_some() {
                return Err(ZoneError::new("snapshot purchase counts are invalid"));
            }
        }
        *self.vendor_sales = restored;
        Ok(())
    }

    /// The limited offers `player_id` has bought from or everyone has bought from this period,
    /// in `(npc, offer)` order (#1589); an offer without a view is full. Built only with the
    /// records sheet, when a sale changed the counts.
    pub(crate) fn vendor_limit_views(&self, player_id: PlayerId) -> Vec<VendorLimitView> {
        let Ok(buyer) = self.buyer(player_id) else {
            return Vec::new();
        };
        let mut views: Vec<VendorLimitView> = self
            .vendor_sales
            .iter()
            .filter(|(key, _)| key.buyer.as_ref().is_none_or(|owner| *owner == buyer))
            .filter_map(|(key, count)| {
                let limit = self.sale_limit(key)?;
                (count.window == limit.window(self.tick)).then(|| VendorLimitView {
                    npc: key.npc,
                    offer: key.offer,
                    sold: count.sold,
                    refills_at: limit.refills_at(self.tick),
                })
            })
            .collect();
        views.sort_unstable_by_key(|view| (view.npc, view.offer));
        views
    }
}

/// Who a per-player count belongs to (#1589): the durable character, so its count outlives a
/// logout within the refill period in this zone, or the session of a player without one.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Buyer {
    Character(CharacterId),
    Session(PlayerId),
}

/// One purchase count the zone remembers (#1589), canonical: `sold` units of `npc`'s offer
/// `offer` in refill period `window`, by `buyer` for a per-player offer and `None` for a
/// global one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VendorSale {
    pub npc: NpcId,
    pub offer: u32,
    pub buyer: Option<Buyer>,
    pub window: u64,
    pub sold: u16,
}

/// A limited offer as one viewer sees it (#1589): `sold` of its count are taken in the period
/// that ends at `refills_at`, by the viewer for a per-player offer and by everyone for a global
/// one. A client treats the view as spent from `refills_at` on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VendorLimitView {
    pub npc: NpcId,
    pub offer: u32,
    pub sold: u16,
    pub refills_at: u64,
}

impl VendorLimitView {
    /// Units of `limit` the viewer may still buy at `tick`.
    #[must_use]
    pub fn remaining(views: &[Self], npc: NpcId, offer: u32, limit: OfferLimit, tick: u64) -> u16 {
        let sold = views
            .iter()
            .find(|view| view.npc == npc && view.offer == offer && tick < view.refills_at)
            .map_or(0, |view| view.sold);
        limit.count.saturating_sub(sold)
    }
}

/// A purchase count's key: global counts (`buyer: None`) first, then each buyer's.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct SaleKey {
    buyer: Option<Buyer>,
    npc: NpcId,
    offer: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SaleCount {
    window: u64,
    sold: u16,
}

/// Every purchase count the zone remembers, by key (#1589).
pub(crate) type VendorSales = BTreeMap<SaleKey, SaleCount>;
