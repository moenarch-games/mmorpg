//! Equipment slots, item stats and the derived player stat rules. Equipping
//! moves a catalog item between a player's own bag and slots atomically;
//! the zone authority sequences and fences those moves.

use crate::inventory::{INVENTORY_SLOTS, Inventory, InventoryError, ItemId, ItemTemplate};
use crate::{ItemStack, PlayerClass, item_template};
use strum::VariantArray;

pub const EQUIPMENT_SLOTS: usize = <EquipmentSlot as strum::VariantArray>::VARIANTS.len();
/// Maximum health each point of equipped stamina adds.
pub const HEALTH_PER_STAMINA: u32 = 5;
/// Points of the class's primary stat per point of damage bonus.
pub const PRIMARY_STAT_PER_DAMAGE: u16 = 2;

/// An equipment slot; the wire and canonical index is its discriminant.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum EquipmentSlot {
    MainHand,
    OffHand,
    Head,
    Chest,
    Legs,
    Feet,
}

impl EquipmentSlot {
    #[must_use]
    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::MainHand),
            1 => Some(Self::OffHand),
            2 => Some(Self::Head),
            3 => Some(Self::Chest),
            4 => Some(Self::Legs),
            5 => Some(Self::Feet),
            _ => None,
        }
    }

    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            Self::MainHand => 0,
            Self::OffHand => 1,
            Self::Head => 2,
            Self::Chest => 3,
            Self::Legs => 4,
            Self::Feet => 5,
        }
    }

    /// Stable camel-case name for exports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::MainHand => "mainHand",
            Self::OffHand => "offHand",
            Self::Head => "head",
            Self::Chest => "chest",
            Self::Legs => "legs",
            Self::Feet => "feet",
        }
    }
}

/// The attributes one item adds while equipped.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ItemStats {
    pub stamina: u8,
    pub strength: u8,
    pub agility: u8,
    pub intellect: u8,
}

impl ItemStats {
    pub const NONE: Self = Self {
        stamina: 0,
        strength: 0,
        agility: 0,
        intellect: 0,
    };
}

/// The sums over every equipped item; players have no base attributes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StatTotals {
    pub stamina: u16,
    pub strength: u16,
    pub agility: u16,
    pub intellect: u16,
}

impl StatTotals {
    /// Maximum health the equipped stamina adds.
    #[must_use]
    pub const fn bonus_health(self) -> u32 {
        self.stamina as u32 * HEALTH_PER_STAMINA
    }

    /// Damage added to the player melee range and direct spell hits: half
    /// the class's primary stat, rounded down. Wardens and players without a
    /// class use strength, Rangers and Rogues agility, Arcanists, Necromancers, Clerics and Druids
    /// intellect.
    #[must_use]
    pub const fn damage_bonus(self, class: Option<PlayerClass>) -> u16 {
        let primary = match class {
            None | Some(PlayerClass::Warden) => self.strength,
            Some(PlayerClass::Ranger | PlayerClass::Rogue) => self.agility,
            Some(
                PlayerClass::Arcanist
                | PlayerClass::Necromancer
                | PlayerClass::Cleric
                | PlayerClass::Druid,
            ) => self.intellect,
        };
        primary / PRIMARY_STAT_PER_DAMAGE
    }
}

/// The largest stamina any combination of catalog items reaches: the most-stamina item of every
/// slot. Bounds recovered heal-over-time amounts. Computed from the catalog when it loads
/// (#1595), since the catalog is content; the running game's [`crate::ruleset::Ruleset`] holds it.
#[must_use]
pub fn max_equipped_stamina() -> u16 {
    crate::ruleset::active().max_equipped_stamina()
}

/// The largest stamina any combination of `items` reaches: the most-stamina item of every slot.
pub(crate) fn stamina_bound(items: &[ItemTemplate]) -> u16 {
    EquipmentSlot::VARIANTS
        .iter()
        .map(|&slot| {
            items
                .iter()
                .filter(|item| item.slot == Some(slot))
                .map(|item| u16::from(item.stats.stamina))
                .max()
                .unwrap_or(0)
        })
        .sum()
}

/// Six slots, each empty or holding one catalog item made for that slot.
/// Private fields keep imported equipment valid.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Equipment {
    slots: [Option<ItemId>; EQUIPMENT_SLOTS],
}

impl Equipment {
    /// Validates imported slots: every item exists and fits its slot, and a
    /// two-handed weapon leaves the off hand empty (#1073).
    pub fn from_slots(slots: [Option<ItemId>; EQUIPMENT_SLOTS]) -> Result<Self, InventoryError> {
        for (slot, item) in EquipmentSlot::VARIANTS.iter().copied().zip(slots) {
            if let Some(item) = item {
                let template = item_template(item).ok_or(InventoryError::UnknownItem)?;
                if template.slot != Some(slot) {
                    return Err(InventoryError::NotEquippable);
                }
            }
        }
        let equipment = Self { slots };
        if equipment.two_handed() && equipment.item(EquipmentSlot::OffHand).is_some() {
            return Err(InventoryError::NotEquippable);
        }
        Ok(equipment)
    }

    #[must_use]
    pub const fn slots(&self) -> &[Option<ItemId>; EQUIPMENT_SLOTS] {
        &self.slots
    }

    #[must_use]
    pub const fn item(&self, slot: EquipmentSlot) -> Option<ItemId> {
        self.slots[slot.index() as usize]
    }

    /// Whether the main hand holds a two-handed weapon (#1073), which leaves the off hand empty.
    #[must_use]
    pub fn two_handed(&self) -> bool {
        self.item(EquipmentSlot::MainHand)
            .and_then(item_template)
            .is_some_and(|template| template.weapon == Some(crate::WeaponFamily::TwoHanded))
    }

    /// The summed stats of every equipped item.
    #[must_use]
    pub fn totals(&self) -> StatTotals {
        let mut totals = StatTotals::default();
        for stats in self
            .slots
            .iter()
            .flatten()
            .filter_map(|&item| item_template(item))
            .map(|template| template.stats)
        {
            totals.stamina += u16::from(stats.stamina);
            totals.strength += u16::from(stats.strength);
            totals.agility += u16::from(stats.agility);
            totals.intellect += u16::from(stats.intellect);
        }
        totals
    }

    /// Equips the item in `bag_slot` into its catalog slot. A previously
    /// equipped item takes its place in the same bag slot, so a full bag
    /// never blocks equipping. A weapon whose family `class` may not wield
    /// (#914) is not equippable. A two-handed weapon and an off-hand item exclude each other
    /// (#1073): equipping one moves the other to the lowest empty bag slot. Refusals change
    /// neither value.
    pub fn equip(
        &mut self,
        bag: &mut Inventory,
        bag_slot: usize,
        class: Option<PlayerClass>,
    ) -> Result<(), InventoryError> {
        let stack = bag
            .slots()
            .get(bag_slot)
            .ok_or(InventoryError::InvalidSlot)?
            .ok_or(InventoryError::EmptySlot)?;
        let template = item_template(stack.item()).ok_or(InventoryError::UnknownItem)?;
        let slot = template.slot.ok_or(InventoryError::NotEquippable)?;
        if template
            .weapon
            .is_some_and(|family| !family.wielded_by(class))
        {
            return Err(InventoryError::NotEquippable);
        }
        let index = usize::from(slot.index());
        let previous = match self.slots[index] {
            Some(item) => Some(ItemStack::new(item, 1)?),
            None => None,
        };
        // Both hands hold a two-handed weapon (#1073): equipping one sends the off-hand item to
        // the bag, and equipping an off-hand item sends the two-handed weapon there.
        let other = match slot {
            EquipmentSlot::MainHand if template.weapon == Some(crate::WeaponFamily::TwoHanded) => {
                Some(EquipmentSlot::OffHand)
            }
            EquipmentSlot::OffHand if self.two_handed() => Some(EquipmentSlot::MainHand),
            _ => None,
        }
        .and_then(|other| Some((usize::from(other.index()), self.item(other)?)));
        // Equippable catalog items stack to one, so the whole stack moves.
        let mut slots = *bag.slots();
        slots[bag_slot] = previous;
        if let Some((other, item)) = other {
            let free = (0..INVENTORY_SLOTS)
                .find(|&free| slots[free].is_none())
                .ok_or(InventoryError::NoCapacity)?;
            slots[free] = Some(ItemStack::new(item, 1)?);
            self.slots[other] = None;
        }
        *bag = Inventory::from_slots(slots);
        self.slots[index] = Some(stack.item());
        Ok(())
    }

    /// Moves the item in `slot` to the lowest empty bag slot. Refusals
    /// change neither value.
    pub fn unequip(&mut self, bag: &mut Inventory, slot: u8) -> Result<(), InventoryError> {
        let index = EquipmentSlot::from_index(slot).ok_or(InventoryError::InvalidSlot)?;
        let index = usize::from(index.index());
        let item = self.slots[index].ok_or(InventoryError::EmptySlot)?;
        let free = (0..INVENTORY_SLOTS)
            .find(|&bag_slot| bag.slots()[bag_slot].is_none())
            .ok_or(InventoryError::NoCapacity)?;
        let mut slots = *bag.slots();
        slots[free] = Some(ItemStack::new(item, 1)?);
        *bag = Inventory::from_slots(slots);
        self.slots[index] = None;
        Ok(())
    }
}

impl crate::ZoneSimulation {
    /// Tick step 1 of `EquipItem` and `UnequipItem`: stages the bag and
    /// equipment, preflights the shared revision, then commits both together
    /// with the health change of the new maximum. Refusals change nothing.
    pub(crate) fn change_equipment(
        &mut self,
        player_id: crate::PlayerId,
        change: impl FnOnce(&mut Equipment, &mut Inventory) -> Result<(), InventoryError>,
    ) -> Result<Option<(crate::ErrorCode, Option<crate::EntityRef>)>, crate::ZoneError> {
        let player = self
            .players
            .get_mut(&player_id)
            .ok_or_else(|| crate::ZoneError::new("equipment owner is absent"))?;
        let (mut equipment, mut bag) = (*player.equipment, (*player.inventory).clone());
        let refusal = match change(&mut equipment, &mut bag) {
            Err(InventoryError::NoCapacity) => Some(crate::ErrorCode::InventoryFull),
            Err(InventoryError::NotEquippable) => Some(crate::ErrorCode::NotEquippable),
            Err(_) => Some(crate::ErrorCode::InvalidInventoryMove),
            // Health follows the changed maximum in the commit.
            Ok(()) => player.commit_bag(bag.into(), Some(equipment)).err(),
        };
        Ok(refusal.map(|code| (code, None)))
    }
}

/// A player's maximum health: level health plus the equipped stamina's bonus. The one definition
/// live players, records and snapshots all use; appearance never changes it (#1370).
#[must_use]
pub(crate) fn max_health(level: u8, equipment: &Equipment) -> u32 {
    crate::unit::player_max_health(level) + equipment.totals().bonus_health()
}

/// A living player's health after its maximum changes: it rises or falls
/// by the same amount, never below 1.
#[must_use]
pub(crate) const fn follow_max_health(health: u32, old_max: u32, new_max: u32) -> u32 {
    if new_max >= old_max {
        health + (new_max - old_max)
    } else {
        let lowered = health.saturating_sub(old_max - new_max);
        if lowered == 0 { 1 } else { lowered }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strum::VariantArray;

    #[test]
    fn slot_indices_round_trip() {
        for &slot in EquipmentSlot::VARIANTS {
            assert_eq!(EquipmentSlot::from_index(slot.index()), Some(slot));
        }
        assert_eq!(EquipmentSlot::from_index(6), None);
    }

    #[test]
    fn the_primary_stat_follows_the_class() {
        let totals = StatTotals {
            stamina: 1,
            strength: 5,
            agility: 3,
            intellect: 4,
        };
        assert_eq!(totals.bonus_health(), 5);
        assert_eq!(totals.damage_bonus(None), 2);
        assert_eq!(totals.damage_bonus(Some(PlayerClass::Warden)), 2);
        assert_eq!(totals.damage_bonus(Some(PlayerClass::Ranger)), 1);
        assert_eq!(totals.damage_bonus(Some(PlayerClass::Arcanist)), 2);
    }
}
