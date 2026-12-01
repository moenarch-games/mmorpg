//! Immutable item content and bounded bag rules. Player ownership and queued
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
    /// Attributes added while equipped; zero for plain bag items.
    pub stats: ItemStats,
}

/// Starter catalog, in stable ID order. Equippable items stack to one;
/// consumable effects, prices and loot tables are separate rules. Quest
/// items are plain bag items that quest content names as collect objectives.
pub const ITEM_CATALOG: [ItemTemplate; 57] = [
    ItemTemplate {
        id: ItemId::new(1),
        name: "Torn Fur",
        max_stack: 20,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(2),
        name: "Worn Dagger",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Dagger),
        stats: ItemStats {
            stamina: 0,
            strength: 2,
            agility: 2,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(3),
        name: "Militia Shortsword",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Sword),
        stats: ItemStats {
            stamina: 1,
            strength: 3,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(4),
        name: "Apprentice Wand",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Staff),
        stats: ItemStats {
            stamina: 0,
            strength: 0,
            agility: 0,
            intellect: 4,
        },
    },
    ItemTemplate {
        id: ItemId::new(5),
        name: "Pine Buckler",
        max_stack: 1,
        slot: Some(EquipmentSlot::OffHand),
        weapon: None,
        stats: ItemStats {
            stamina: 2,
            strength: 0,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(6),
        name: "Cloth Hood",
        max_stack: 1,
        slot: Some(EquipmentSlot::Head),
        weapon: None,
        stats: ItemStats {
            stamina: 1,
            strength: 0,
            agility: 0,
            intellect: 2,
        },
    },
    ItemTemplate {
        id: ItemId::new(7),
        name: "Padded Tunic",
        max_stack: 1,
        slot: Some(EquipmentSlot::Chest),
        weapon: None,
        stats: ItemStats {
            stamina: 2,
            strength: 0,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(8),
        name: "Padded Trousers",
        max_stack: 1,
        slot: Some(EquipmentSlot::Legs),
        weapon: None,
        stats: ItemStats {
            stamina: 1,
            strength: 0,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(9),
        name: "Worn Boots",
        max_stack: 1,
        slot: Some(EquipmentSlot::Feet),
        weapon: None,
        stats: ItemStats {
            stamina: 1,
            strength: 0,
            agility: 2,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(10),
        name: "Wolf Pelt",
        max_stack: 10,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(11),
        name: "Sunken Relic",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // Level 6 rewards of *Deeper into the Hollow* (#160), one per class's primary stat.
    ItemTemplate {
        id: ItemId::new(12),
        name: "Brute-Breaker Mace",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Mace),
        stats: ItemStats {
            stamina: 2,
            strength: 5,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(13),
        name: "Greyfang Scout Jerkin",
        max_stack: 1,
        slot: Some(EquipmentSlot::Chest),
        weapon: None,
        stats: ItemStats {
            stamina: 2,
            strength: 0,
            agility: 4,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(14),
        name: "Hollow-Delver's Cowl",
        max_stack: 1,
        slot: Some(EquipmentSlot::Head),
        weapon: None,
        stats: ItemStats {
            stamina: 2,
            strength: 0,
            agility: 0,
            intellect: 4,
        },
    },
    // Level 7 boss rewards of the Redbrand Depths (#404 part 3): Captain Ulric Thorn's shared
    // Need/Greed pool.
    ItemTemplate {
        id: ItemId::new(15),
        name: "Thornreaver Blade",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Sword),
        stats: ItemStats {
            stamina: 3,
            strength: 6,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(16),
        name: "Captain's Scarred Brigandine",
        max_stack: 1,
        slot: Some(EquipmentSlot::Chest),
        weapon: None,
        stats: ItemStats {
            stamina: 5,
            strength: 2,
            agility: 2,
            intellect: 0,
        },
    },
    // No trinket slot exists; this off-hand token stands in for one.
    ItemTemplate {
        id: ItemId::new(17),
        name: "Redbrand Command Signet",
        max_stack: 1,
        slot: Some(EquipmentSlot::OffHand),
        weapon: None,
        stats: ItemStats {
            stamina: 3,
            strength: 0,
            agility: 2,
            intellect: 3,
        },
    },
    // The one-time reward of *The Captain Below* (#160), never in Thorn's repeatable pool.
    ItemTemplate {
        id: ItemId::new(18),
        name: "Marshal's Commendation Greaves",
        max_stack: 1,
        slot: Some(EquipmentSlot::Feet),
        weapon: None,
        stats: ItemStats {
            stamina: 1,
            strength: 3,
            agility: 3,
            intellect: 3,
        },
    },
    // The region's quest items (#820): what its creatures carry while a quest needs it.
    ItemTemplate {
        id: ItemId::new(19),
        name: "Boar Tusk",
        max_stack: 10,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(20),
        name: "Stolen Grain Sack",
        max_stack: 10,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(21),
        name: "Lurker Scale",
        max_stack: 10,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(22),
        name: "Redbrand Orders",
        max_stack: 5,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The spear family's first weapon (#885): the longest reach, sold beside the shortsword.
    ItemTemplate {
        id: ItemId::new(23),
        name: "Militia Spear",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Spear),
        stats: ItemStats {
            stamina: 1,
            strength: 3,
            agility: 0,
            intellect: 0,
        },
    },
    // Hybrid loot (#918): rolled variants of the shortsword and the spear, and Garrick
    // Redbrand's named cleaver; `finds` holds their quality, trait and source.
    ItemTemplate {
        id: ItemId::new(24),
        name: "Fine Militia Shortsword",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Sword),
        stats: ItemStats {
            stamina: 2,
            strength: 4,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(25),
        name: "Balanced Militia Shortsword",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Sword),
        stats: ItemStats {
            stamina: 1,
            strength: 3,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(26),
        name: "Long-hafted Militia Spear",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Spear),
        stats: ItemStats {
            stamina: 1,
            strength: 3,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(27),
        name: "Garrick's Cleaver",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Sword),
        stats: ItemStats {
            stamina: 2,
            strength: 5,
            agility: 0,
            intellect: 0,
        },
    },
    // Gathering and the smith's recipe (#917): ridge ore, a boar's hide, and the boar-spear
    // the Outpost smith makes from them; `finds` holds the spear's trait and source.
    ItemTemplate {
        id: ItemId::new(28),
        name: "Iron Ore",
        max_stack: 20,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(29),
        name: "Boar Hide",
        max_stack: 10,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(30),
        name: "Hollowpine Boar-Spear",
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::Spear),
        stats: ItemStats {
            stamina: 1,
            strength: 4,
            agility: 0,
            intellect: 0,
        },
    },
    // The sacks the Wolfrun pack dragged off the abandoned cart, for *The Wolfrun Cart* (#984).
    ItemTemplate {
        id: ItemId::new(31),
        name: "Supply Sack",
        max_stack: 5,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The great weapons (#1073), forged at the Outpost smithy: one two-handed row, four looks
    // ([`GreatWeapon`]). Equipping one empties the off hand.
    great_weapon(GreatWeapon::Maul, "Ironbound Maul"),
    great_weapon(GreatWeapon::GreatHammer, "Smith's Great Hammer"),
    great_weapon(GreatWeapon::GreatAxe, "Woodsman's Great Axe"),
    great_weapon(GreatWeapon::Greatsword, "Outpost Greatsword"),
    // The smith's trial arms (#1019), lent for *The Smith's Trial*: one per hand the classes
    // wield, a starter weapon's strength, returned at the turn-in.
    trial_weapon(36, "Wulfric's Trial Blade", WeaponFamily::Sword),
    trial_weapon(37, "Wulfric's Trial Staff", WeaponFamily::Staff),
    trial_weapon(38, "Wulfric's Trial Mace", WeaponFamily::Mace),
    // The Core Vale's quest supplies (#1019): a bandage for a wounded guard, a farmhand's fever
    // draught and the toll pass a courier dropped.
    ItemTemplate {
        id: ItemId::new(39),
        name: "Clean Bandage",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(40),
        name: "Fever Draught",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(41),
        name: "Forged Toll Pass",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The rubbing of the Sunken Shrine's drowned inscription (#1019), worth nothing to a vendor.
    ItemTemplate {
        id: ItemId::new(42),
        name: "Inscription Rubbing",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // Old Bertil's hidden heirloom (#1019), worth nothing to a vendor.
    ItemTemplate {
        id: ItemId::new(43),
        name: "Bertil's Locket",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // Shepherd Lise's bait and snare for the hedges of her fold (#1019), worth nothing to a vendor.
    ItemTemplate {
        id: ItemId::new(44),
        name: "Tainted Mutton",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(45),
        name: "Wolf Snare",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The barrow's torc Cobb the Digger took (#1019), worth nothing to a vendor.
    ItemTemplate {
        id: ItemId::new(46),
        name: "Barrow Torc",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The pitch-soaked tinder that lights the Downs signal (#1019), a quest supply.
    ItemTemplate {
        id: ItemId::new(47),
        name: "Signal Tinder",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The orders the Redbrand supply patrol's packbearer carries (#1019), worth nothing to a
    // vendor.
    ItemTemplate {
        id: ItemId::new(48),
        name: "Redbrand Order Pouch",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The iron block of Ferryman Osk's ford rope, lost on the ford's bed (#1019), and the token
    // from the smuggler's shipment above the ford, both worth nothing to a vendor.
    ItemTemplate {
        id: ItemId::new(49),
        name: "Rope Block",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(50),
        name: "Smuggler's Token",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // Osk's gut-baited line that turns a river crayfish aside (#1019), a supply worth nothing to
    // a vendor.
    ItemTemplate {
        id: ItemId::new(51),
        name: "Crayfish Lure",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // Westmere Tarn's quest items (#1019), all worth nothing to a vendor: the lead weight off
    // Brann's bitten net, found on the tarn's bed; his gut-baited lure that raises Old Tarnjaw;
    // the sketch of the Crown Track made on the lookout rock; and the hook knife from the
    // net-cutters' stash.
    ItemTemplate {
        id: ItemId::new(52),
        name: "Brann's Net Weight",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(53),
        name: "Tarn Lure",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(54),
        name: "Crown Track Sketch",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    ItemTemplate {
        id: ItemId::new(55),
        name: "Netcutter's Hook",
        max_stack: 1,
        slot: None,
        weapon: None,
        stats: ItemStats::NONE,
    },
    // The rare enemies' named equipment (#1388, Atlas 5.3.i1388): distinctive pieces of a
    // level 5 elite's worth, good to wear without outclassing the crafted and quest gear.
    ItemTemplate {
        id: ItemId::new(56),
        name: "Ironback Hide Jerkin",
        max_stack: 1,
        slot: Some(EquipmentSlot::Chest),
        weapon: None,
        stats: ItemStats {
            stamina: 3,
            strength: 2,
            agility: 0,
            intellect: 0,
        },
    },
    ItemTemplate {
        id: ItemId::new(57),
        name: "Deserter's Faded Cowl",
        max_stack: 1,
        slot: Some(EquipmentSlot::Head),
        weapon: None,
        stats: ItemStats {
            stamina: 2,
            strength: 1,
            agility: 2,
            intellect: 0,
        },
    },
];

/// A trial weapon's catalog row (#1019): a main-hand weapon of `family` with the strength of
/// the level 3 Militia Shortsword, in the stat its wielders use.
const fn trial_weapon(id: u32, name: &'static str, family: WeaponFamily) -> ItemTemplate {
    let stats = match family {
        WeaponFamily::Staff => ItemStats {
            stamina: 1,
            strength: 0,
            agility: 0,
            intellect: 3,
        },
        WeaponFamily::Mace => ItemStats {
            stamina: 1,
            strength: 1,
            agility: 0,
            intellect: 2,
        },
        _ => ItemStats {
            stamina: 1,
            strength: 2,
            agility: 1,
            intellect: 0,
        },
    };
    ItemTemplate {
        id: ItemId::new(id),
        name,
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(family),
        stats,
    }
}

/// A great weapon's catalog row (#1073): a two-handed main-hand weapon, the strength of the
/// level 6 Brute-Breaker Mace.
const fn great_weapon(look: GreatWeapon, name: &'static str) -> ItemTemplate {
    ItemTemplate {
        id: look.item(),
        name,
        max_stack: 1,
        slot: Some(EquipmentSlot::MainHand),
        weapon: Some(WeaponFamily::TwoHanded),
        stats: ItemStats {
            stamina: 2,
            strength: 5,
            agility: 0,
            intellect: 0,
        },
    }
}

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
    ITEM_CATALOG.iter().find(|item| item.id == id)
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
            item: ItemId::new(1),
            quantity: 3,
        });
        slots[1] = Some(ItemStack {
            item: ItemId::new(2),
            quantity: 1,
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
