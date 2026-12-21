//! Greyhaven's item catalog (#1633): equippable items stack to one and only they carry stats,
//! great weapons take both hands, and rolled finds cover their variants' buckets. Moved from
//! the unit tests of `equipment.rs` and `finds.rs` (#1633).
use mmorpg_core::{
    EQUIPMENT_SLOTS, Equipment, EquipmentSlot, GreatWeapon, INVENTORY_SLOTS, Inventory,
    InventoryError, ItemId, ItemStack, ItemStats, PlayerClass, WeaponFamily, item_catalog,
    item_template, max_equipped_stamina, roll_variant, rolls_as,
};
use mmorpg_greyhaven::greyhaven_vale;
use strum::VariantArray;

const BUCKLER: ItemId = ItemId::new(5);
const SHORTSWORD: ItemId = ItemId::new(3);
const SPEAR: ItemId = ItemId::new(23);
const WARDEN: Option<PlayerClass> = Some(PlayerClass::Warden);

fn bag(items: &[ItemId]) -> Inventory {
    let mut slots = [None; INVENTORY_SLOTS];
    for (slot, &item) in slots.iter_mut().zip(items) {
        *slot = Some(ItemStack::new(item, 1).unwrap());
    }
    Inventory::from_slots(slots)
}

fn held(equipment: &Equipment) -> [Option<ItemId>; 2] {
    [EquipmentSlot::MainHand, EquipmentSlot::OffHand].map(|slot| equipment.item(slot))
}

#[test]
fn equippable_items_stack_to_one() {
    greyhaven_vale::install();
    for item in item_catalog() {
        if item.slot.is_some() {
            assert_eq!(item.max_stack, 1, "{}", item.name);
        } else {
            assert_eq!(item.stats, ItemStats::NONE, "{}", item.name);
        }
    }
    assert_eq!(max_equipped_stamina(), 15);
}

#[test]
fn a_great_weapon_and_an_off_hand_item_exclude_each_other() {
    greyhaven_vale::install();
    let maul = GreatWeapon::Maul.item();
    let mut equipment = Equipment::default();
    let mut inventory = bag(&[SHORTSWORD, BUCKLER, maul]);
    equipment.equip(&mut inventory, 0, WARDEN).unwrap();
    equipment.equip(&mut inventory, 1, WARDEN).unwrap();
    assert_eq!(held(&equipment), [Some(SHORTSWORD), Some(BUCKLER)]);
    // The maul takes both hands: the shortsword takes its bag slot, the buckler the
    // lowest empty one.
    equipment.equip(&mut inventory, 2, WARDEN).unwrap();
    assert_eq!(held(&equipment), [Some(maul), None]);
    assert!(equipment.two_handed());
    assert_eq!(inventory.count(SHORTSWORD) + inventory.count(BUCKLER), 2);
    assert_eq!(inventory.slots()[2].map(ItemStack::item), Some(SHORTSWORD));
    // Taking up the buckler again puts the maul away.
    let buckler = (0..INVENTORY_SLOTS)
        .find(|&slot| inventory.slots()[slot].map(ItemStack::item) == Some(BUCKLER))
        .unwrap();
    equipment.equip(&mut inventory, buckler, WARDEN).unwrap();
    assert_eq!(held(&equipment), [None, Some(BUCKLER)]);
    assert_eq!(inventory.count(maul), 1);
    // A restored record never holds both.
    let mut slots = [None; EQUIPMENT_SLOTS];
    slots[0] = Some(maul);
    slots[1] = Some(BUCKLER);
    assert_eq!(
        Equipment::from_slots(slots),
        Err(InventoryError::NotEquippable)
    );
}

#[test]
fn a_full_bag_refuses_the_great_weapon_without_a_change() {
    greyhaven_vale::install();
    let maul = GreatWeapon::Greatsword.item();
    let mut equipment = Equipment::default();
    let mut inventory = bag(&[SHORTSWORD, BUCKLER]);
    equipment.equip(&mut inventory, 0, WARDEN).unwrap();
    equipment.equip(&mut inventory, 1, WARDEN).unwrap();
    let mut slots = *inventory.slots();
    slots[0] = Some(ItemStack::new(maul, 1).unwrap());
    for slot in &mut slots[1..] {
        *slot = Some(ItemStack::new(ItemId::new(1), 1).unwrap());
    }
    let mut inventory = Inventory::from_slots(slots);
    let before = (equipment, inventory.clone());
    assert_eq!(
        equipment.equip(&mut inventory, 0, WARDEN),
        Err(InventoryError::NoCapacity)
    );
    assert_eq!((equipment, inventory), before);
    // Only the Warden wields one.
    assert_eq!(
        Equipment::default().equip(&mut bag(&[maul]), 0, Some(PlayerClass::Ranger)),
        Err(InventoryError::NotEquippable)
    );
}

#[test]
fn every_great_weapon_is_a_two_handed_catalog_item() {
    greyhaven_vale::install();
    for &look in GreatWeapon::VARIANTS {
        let item = item_template(look.item()).unwrap();
        assert_eq!(item.weapon, Some(WeaponFamily::TwoHanded), "{look:?}");
        assert_eq!(GreatWeapon::of_item(look.item()), Some(look));
        assert_eq!(GreatWeapon::from_code(look.code()), Some(look));
    }
    assert_eq!(GreatWeapon::of_item(ItemId::new(31)), None);
    assert_eq!(GreatWeapon::of_item(ItemId::new(36)), None);
}

#[test]
fn rolled_variants_cover_their_buckets() {
    greyhaven_vale::install();
    let picks: Vec<_> = (0..8)
        .map(|roll| roll_variant(SHORTSWORD, roll).get())
        .collect();
    assert_eq!(picks, [3, 3, 3, 3, 24, 24, 25, 25]);
    assert_eq!(roll_variant(ItemId::new(2), 7), ItemId::new(2));
    assert!(rolls_as(SHORTSWORD, ItemId::new(25)) && !rolls_as(SPEAR, ItemId::new(25)));
    assert!(!rolls_as(SHORTSWORD, ItemId::new(27)));
}
