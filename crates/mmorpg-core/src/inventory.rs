//! Item templates, their rules and bounded bag rules; the catalog itself is content
//! (`content/greyhaven/items/`, #1595). Player ownership and queued
//! intents are integrated separately; this value never grants network authority.

use std::{error::Error, fmt};

use crate::WeaponFamily;
use crate::equipment::{EquipmentSlot, ItemStats};

pub const INVENTORY_SLOTS: usize = 16;

/// Stable catalog identity. Zero and unknown values fail closed on lookup.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ItemId(u32);

impl ItemId {
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemTemplate {
    pub id: ItemId,
    pub name: &'static str,
    pub max_stack: u16,
    /// The equipment slot the item fits; `None` for plain bag items.
    pub slot: Option<EquipmentSlot>,
    /// A main-hand weapon's melee family (#885), which times and shapes its basic strikes;
    /// `None` for everything else.
    pub weapon: Option<WeaponFamily>,
    /// The fight weapon a main-hand weapon is under the fresh fighting rules (#1908), named by
    /// the item data; `None` for a weapon whose moves do not exist yet and for everything else.
    /// Those rules read only this, the earlier ones only `weapon`.
    pub fight: Option<crate::FightWeapon>,
    /// A weapon in each hand as one item (#1908): it takes both hands
    /// ([`Self::takes_both_hands`]).
    pub pair: bool,
    /// An off-hand item that is a shield (#1908).
    pub shield: bool,
    /// The item's own model (#1910): the key of its `humanoid-equipment` entry, named by the
    /// item data. A fresh fighter holds it; a fight weapon and a shield always name one. Core
    /// only carries the key: whether the fetched bundle has it is a client's to check.
    pub model: Option<&'static str>,
    /// Attributes added while equipped; zero for plain bag items.
    pub stats: ItemStats,
}

/// What every `humanoid-equipment` entry key starts with.
const MODEL_PREFIX: &str = "equipment.";

impl ItemTemplate {
    /// Whether the item fills both hands, so the off hand stays empty: a two-handed weapon
    /// (#1073) or a pair (#1908).
    #[must_use]
    pub fn takes_both_hands(&self) -> bool {
        self.weapon == Some(WeaponFamily::TwoHanded) || self.pair
    }

    /// The rules every catalog item keeps: a nonzero ID and a name, room for at least one in a
    /// stack, gear that stacks to one, stats only on gear, a melee family only on a main-hand
    /// weapon, a fight weapon and a pair only on such a weapon, a shield only in the off
    /// hand, and a model (an equipment entry's key) on gear only and on every fight weapon and
    /// shield.
    pub fn check(&self) -> Result<(), &'static str> {
        if (self.fight.is_some() || self.pair) && self.weapon.is_none() {
            return Err("only a weapon names a fight weapon or is a pair");
        }
        if self.shield && self.slot != Some(EquipmentSlot::OffHand) {
            return Err("a shield goes in the off hand");
        }
        match self.model {
            Some(_) if self.slot.is_none() => return Err("only gear names a model"),
            Some(model)
                if model
                    .strip_prefix(MODEL_PREFIX)
                    .is_none_or(|rest| rest.is_empty() || rest.contains(char::is_whitespace)) =>
            {
                return Err("a model is an equipment entry's key (equipment.…)");
            }
            None if self.fight.is_some() || self.shield => {
                return Err("a fight weapon and a shield name their model");
            }
            _ => {}
        }
        if self.id.get() == 0 {
            return Err("item ID 0 is reserved");
        }
        if self.name.trim().is_empty() {
            return Err("an item has a name");
        }
        if self.max_stack == 0 {
            return Err("an item stacks to at least one");
        }
        match self.slot {
            Some(_) if self.max_stack != 1 => Err("gear stacks to one"),
            None if self.stats != ItemStats::default() => Err("only gear has stats"),
            _ if self.weapon.is_some() && self.slot != Some(EquipmentSlot::MainHand) => {
                Err("a weapon goes in the main hand")
            }
            _ if self.weapon == Some(WeaponFamily::Unarmed) => Err("a weapon is not unarmed"),
            _ => Ok(()),
        }
    }
}

/// Every catalog item, in stable ID order: content (`content/greyhaven/items/`, #1595), checked
/// when it loads. Equippable items stack to one; consumable effects, prices and loot tables are
/// separate rules. Quest items are plain bag items that quest content names as collect
/// objectives. The running game's [`crate::ruleset::Ruleset`] holds it.
#[must_use]
pub fn item_catalog() -> &'static [ItemTemplate] {
    crate::ruleset::active().items()
}

/// What one unit of a catalog item is worth, and its category; `None` for an unknown item. The
/// running game's [`crate::ruleset::Ruleset`] holds it.
#[must_use]
pub fn item_value(item: ItemId) -> Option<crate::ItemValue> {
    crate::ruleset::active().value(item)
}

/// The items a new character of `class` starts with equipped (#1884): its class's starter
/// weapon in the main hand, and the Warden's starter shield. An empty main hand fights unarmed,
/// and under the fresh fighting rules not at all, so this is what gives a new character a
/// weapon it can fight with (#1908). The running game's [`crate::ruleset::Ruleset`] holds them.
pub fn class_starter_items(class: crate::PlayerClass) -> impl Iterator<Item = ItemId> {
    crate::ruleset::active()
        .starters()
        .iter()
        .filter(move |(starter, _)| *starter == class)
        .map(|&(_, item)| item)
}

/// The stacks every new player's bag starts with ([`Inventory::starter`]); loading the catalog
/// checks each fits its item.
pub const STARTER_GRANT: [(ItemId, u16); 2] = [(ItemId::new(1), 3), (ItemId::new(2), 1)];

/// Which great weapon a two-handed item is (#1073): they share one
/// [`WeaponFamily::TwoHanded`] row and differ only in the model and strike clip clients show.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum GreatWeapon {
    /// `equipment.warhammer.maul`.
    Maul,
    /// `equipment.hammer.great`.
    GreatHammer,
    /// `equipment.axe.great`.
    GreatAxe,
    /// `equipment.sword.great`.
    Greatsword,
}

impl GreatWeapon {
    /// Stable wire code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Maul => 0,
            Self::GreatHammer => 1,
            Self::GreatAxe => 2,
            Self::Greatsword => 3,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Maul),
            1 => Some(Self::GreatHammer),
            2 => Some(Self::GreatAxe),
            3 => Some(Self::Greatsword),
            _ => None,
        }
    }

    /// Its catalog item.
    #[must_use]
    pub const fn item(self) -> ItemId {
        ItemId::new(32 + self.code() as u32)
    }

    /// The great weapon `item` is, if any.
    #[must_use]
    pub const fn of_item(item: ItemId) -> Option<Self> {
        match item.get().checked_sub(32) {
            Some(code) if code <= u8::MAX as u32 => Self::from_code(code as u8),
            _ => None,
        }
    }
}

#[must_use]
pub fn item_template(id: ItemId) -> Option<&'static ItemTemplate> {
    let catalog = item_catalog();
    catalog
        .binary_search_by_key(&id, |item| item.id)
        .ok()
        .map(|index| &catalog[index])
}

/// A nonempty, catalog-valid stack. Private fields prevent invalid imported
/// state; decoders must use `new` rather than repairing an invalid quantity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemStack {
    item: ItemId,
    quantity: u16,
}

impl ItemStack {
    pub fn new(item: ItemId, quantity: u16) -> Result<Self, InventoryError> {
        let template = item_template(item).ok_or(InventoryError::UnknownItem)?;
        if quantity == 0 || quantity > template.max_stack {
            return Err(InventoryError::InvalidQuantity);
        }
        Ok(Self { item, quantity })
    }

    #[must_use]
    pub const fn item(self) -> ItemId {
        self.item
    }

    #[must_use]
    pub const fn quantity(self) -> u16 {
        self.quantity
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InventoryError {
    UnknownItem,
    InvalidQuantity,
    InvalidSlot,
    EmptySlot,
    InsufficientItems,
    NoCapacity,
    IncompatibleStacks,
    /// The item has no equipment slot, or does not fit the slot it is in.
    NotEquippable,
}

impl fmt::Display for InventoryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::UnknownItem => "unknown item",
            Self::InvalidQuantity => "invalid item quantity",
            Self::InvalidSlot => "invalid inventory slot",
            Self::EmptySlot => "empty inventory slot",
            Self::InsufficientItems => "insufficient items",
            Self::NoCapacity => "insufficient inventory capacity",
            Self::IncompatibleStacks => "cannot split into a different item stack",
            Self::NotEquippable => "item cannot be equipped there",
        })
    }
}

impl Error for InventoryError {}

/// Exactly 16 ordered slots. Mutations are atomic and allocation-free.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Inventory {
    slots: [Option<ItemStack>; INVENTORY_SLOTS],
}

impl Inventory {
    /// A deterministic admission grant, not a client operation.
    pub(crate) const fn starter() -> Self {
        let mut slots = [None; INVENTORY_SLOTS];
        slots[0] = Some(ItemStack {
            item: STARTER_GRANT[0].0,
            quantity: STARTER_GRANT[0].1,
        });
        slots[1] = Some(ItemStack {
            item: STARTER_GRANT[1].0,
            quantity: STARTER_GRANT[1].1,
        });
        Self { slots }
    }

    /// Imported stacks have already passed `ItemStack::new`; array length
    /// enforces capacity without accepting or truncating excess slots.
    #[must_use]
    pub const fn from_slots(slots: [Option<ItemStack>; INVENTORY_SLOTS]) -> Self {
        Self { slots }
    }

    #[must_use]
    pub const fn slots(&self) -> &[Option<ItemStack>; INVENTORY_SLOTS] {
        &self.slots
    }

    /// Fill existing matching stacks in slot order, then empty slots in slot
    /// order. Either the entire quantity fits or the original bag is retained.
    pub fn insert(&mut self, item: ItemId, quantity: u16) -> Result<(), InventoryError> {
        let template = item_template(item).ok_or(InventoryError::UnknownItem)?;
        if quantity == 0 {
            return Err(InventoryError::InvalidQuantity);
        }
        let mut slots = self.slots;
        let mut remaining = quantity;
        for stack in slots
            .iter_mut()
            .flatten()
            .filter(|stack| stack.item == item)
        {
            let added = remaining.min(template.max_stack - stack.quantity);
            stack.quantity += added;
            remaining -= added;
        }
        for slot in &mut slots {
            if slot.is_none() && remaining > 0 {
                let added = remaining.min(template.max_stack);
                *slot = Some(ItemStack {
                    item,
                    quantity: added,
                });
                remaining -= added;
            }
        }
        if remaining > 0 {
            return Err(InventoryError::NoCapacity);
        }
        self.slots = slots;
        Ok(())
    }

    /// Units of `item` across every slot.
    #[must_use]
    pub fn count(&self, item: ItemId) -> u32 {
        self.slots
            .iter()
            .flatten()
            .filter(|stack| stack.item == item)
            .map(|stack| u32::from(stack.quantity))
            .sum()
    }

    /// Takes `quantity` units of `item` from its stacks in slot order. Without
    /// enough units the bag stays unchanged.
    pub fn remove_item(&mut self, item: ItemId, quantity: u16) -> Result<(), InventoryError> {
        if quantity == 0 {
            return Err(InventoryError::InvalidQuantity);
        }
        if self.count(item) < u32::from(quantity) {
            return Err(InventoryError::InsufficientItems);
        }
        let mut remaining = quantity;
        for slot in &mut self.slots {
            let Some(stack) = slot else { continue };
            if stack.item != item || remaining == 0 {
                continue;
            }
            let taken = remaining.min(stack.quantity);
            remaining -= taken;
            *slot = (taken < stack.quantity).then_some(ItemStack {
                item,
                quantity: stack.quantity - taken,
            });
        }
        Ok(())
    }

    /// Takes `quantity` items from one occupied slot, emptying it when the
    /// whole stack goes. Invalid slots, empty slots, zero or excess
    /// quantities leave the bag unchanged.
    pub fn remove(&mut self, slot: usize, quantity: u16) -> Result<ItemStack, InventoryError> {
        let stack = self
            .slots
            .get(slot)
            .ok_or(InventoryError::InvalidSlot)?
            .ok_or(InventoryError::EmptySlot)?;
        if quantity == 0 {
            return Err(InventoryError::InvalidQuantity);
        }
        if quantity > stack.quantity {
            return Err(InventoryError::InsufficientItems);
        }
        self.slots[slot] = (quantity < stack.quantity).then_some(ItemStack {
            item: stack.item,
            quantity: stack.quantity - quantity,
        });
        Ok(ItemStack {
            item: stack.item,
            quantity,
        })
    }

    /// Move/split into an empty slot or merge with the same item. A complete
    /// stack moved onto a different item swaps slots; a partial swap is refused.
    /// A validated move to the same slot is a no-op. No partial merges occur.
    pub fn move_stack(
        &mut self,
        source: usize,
        destination: usize,
        quantity: u16,
    ) -> Result<(), InventoryError> {
        let source_stack = self.slots.get(source).ok_or(InventoryError::InvalidSlot)?;
        let destination_stack = self
            .slots
            .get(destination)
            .ok_or(InventoryError::InvalidSlot)?;
        let stack = source_stack.ok_or(InventoryError::EmptySlot)?;
        if quantity == 0 {
            return Err(InventoryError::InvalidQuantity);
        }
        if quantity > stack.quantity {
            return Err(InventoryError::InsufficientItems);
        }
        if source == destination {
            return Ok(());
        }
        let target = match *destination_stack {
            Some(target) if target.item != stack.item => {
                if quantity != stack.quantity {
                    return Err(InventoryError::IncompatibleStacks);
                }
                self.slots.swap(source, destination);
                return Ok(());
            }
            Some(target) => {
                let max_stack = item_template(stack.item)
                    .ok_or(InventoryError::UnknownItem)?
                    .max_stack;
                if quantity > max_stack - target.quantity {
                    return Err(InventoryError::NoCapacity);
                }
                ItemStack {
                    item: stack.item,
                    quantity: target.quantity + quantity,
                }
            }
            None => ItemStack {
                item: stack.item,
                quantity,
            },
        };
        self.slots[destination] = Some(target);
        self.slots[source] = if quantity == stack.quantity {
            None
        } else {
            Some(ItemStack {
                item: stack.item,
                quantity: stack.quantity - quantity,
            })
        };
        Ok(())
    }
}
