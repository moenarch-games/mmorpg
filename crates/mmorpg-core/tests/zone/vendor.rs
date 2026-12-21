//! Vendors through the public zone API: atomic purchases and sales, every
//! refusal leaving bag, copper and revision unchanged, content identity and
//! canonical continuation of pending trades.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    EntityRef, ErrorCode, INVENTORY_SLOTS, Inventory, ItemId, ItemStack, Npc, NpcId, NpcRole,
    VENDOR_REACH_UNITS, VendorOffer, VendorStock, VendorStockError, ZoneCommand, ZoneContent,
    ZoneEvent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::{fenford_trader_stock, greyhaven_vale, smith_stock, starter_vendor_stock};
use support::arena;

const FUR: ItemId = ItemId::new(1);
const DAGGER: ItemId = ItemId::new(2);
const SHORTSWORD: ItemId = ItemId::new(3);
const TROUSERS: ItemId = ItemId::new(8);
const BOOTS: ItemId = ItemId::new(9);
const VENDOR: NpcId = NpcId::new(3);
const GUARD: NpcId = NpcId::new(6);
/// The starter stock lists the Worn Dagger first (4 copper), Worn Boots
/// second (12 copper) and the Militia Shortsword seventh (25 copper).
const DAGGER_OFFER: u32 = 0;
const BOOTS_OFFER: u32 = 1;
const SHORTSWORD_OFFER: u32 = 6;

type Bag = [Option<ItemStack>; INVENTORY_SLOTS];
/// Vendor position, bag, copper, health, command, refusal and its target.
type RefusalCase = (
    [i32; 2],
    Bag,
    u32,
    Option<u32>,
    ZoneCommand,
    ErrorCode,
    Option<EntityRef>,
);

fn stack(item: ItemId, quantity: u16) -> Option<ItemStack> {
    Some(ItemStack::new(item, quantity).unwrap())
}

/// Copper Bram pays for one unit of `item` (#1558).
fn bram_pays(item: ItemId) -> u32 {
    starter_vendor_stock().sale_price(item).unwrap()
}

fn starter_bag() -> Bag {
    let mut bag = [None; INVENTORY_SLOTS];
    bag[0] = stack(FUR, 3);
    bag[1] = stack(DAGGER, 1);
    bag
}

fn npc(id: NpcId, role: NpcRole, position: [i32; 2]) -> Npc {
    Npc {
        role,
        ..arena::npc(id.get(), position)
    }
}

/// An arena with the starter vendor `vendor_at` and a guard, both bound to
/// vendor catalog 1, and one player at the origin restored with `bag`,
/// `copper` and `health` (full when `None`).
fn market(vendor_at: [i32; 2], bag: Bag, copper: u32, health: Option<u32>) -> ZoneSimulation {
    let content = ZoneContent::clone(&arena::arena(
        vec![],
        vec![],
        vec![
            npc(VENDOR, NpcRole::Vendor, vendor_at),
            npc(GUARD, NpcRole::Guard, [0, -600]),
        ],
    ))
    .with_vendors(vec![(VENDOR, starter_vendor_stock())])
    .unwrap();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::new(content)).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    let player = &mut state.players[0];
    player.inventory = Inventory::from_slots(bag);
    player.copper = copper;
    if let Some(health) = health {
        player.combat.health = health;
    }
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

/// Beside the vendor: 3 m west of the player.
fn near(bag: Bag, copper: u32) -> ZoneSimulation {
    market([-300, 0], bag, copper, None)
}

fn step(zone: &mut ZoneSimulation, sequence: u32, command: ZoneCommand) -> Vec<ZoneEvent> {
    zone.apply_command(1, sequence, command).unwrap();
    zone.advance_tick().unwrap();
    zone.snapshot_for_player(1).unwrap().events
}

fn buy(offer: u32, quantity: u16) -> ZoneCommand {
    ZoneCommand::BuyItem {
        npc: VENDOR,
        offer,
        quantity,
    }
}

fn sell(bag_slot: u8, quantity: u16) -> ZoneCommand {
    ZoneCommand::SellItem {
        npc: VENDOR,
        bag_slot,
        quantity,
    }
}

#[test]
fn buying_and_selling_move_items_and_copper_together_under_the_bag_revision() {
    mmorpg_greyhaven::install();
    let mut zone = near(starter_bag(), 30);
    let before = zone.snapshot().unwrap().players.remove(0);
    assert!(step(&mut zone, 1, buy(BOOTS_OFFER, 1)).is_empty());
    let state = zone.snapshot().unwrap();
    let player = &state.players[0];
    assert_eq!(player.copper, 18);
    assert_eq!(player.inventory.slots()[2], stack(BOOTS, 1));
    assert_eq!(player.inventory_revision, before.inventory_revision + 1);
    let view = zone.snapshot_for_player(1).unwrap();
    assert_eq!(view.viewer.copper, 18);
    assert_eq!(view.inventory.as_ref(), Some(&player.inventory));

    // Selling part of a stack pays its sale value per unit.
    assert!(step(&mut zone, 2, sell(0, 2)).is_empty());
    let player = zone.snapshot().unwrap().players.remove(0);
    assert_eq!(player.copper, 18 + 2 * bram_pays(FUR));
    assert_eq!(player.inventory.slots()[0], stack(FUR, 1));
    // Selling the rest empties the slot.
    assert!(step(&mut zone, 3, sell(1, 1)).is_empty());
    let player = zone.snapshot().unwrap().players.remove(0);
    assert_eq!(player.copper, 20 + bram_pays(DAGGER));
    assert_eq!(player.inventory.slots()[1], None);
    assert_eq!(player.inventory_revision, before.inventory_revision + 3);

    // A multi-unit purchase of a stack-one item fills one slot per unit.
    let mut zone = near(starter_bag(), 24);
    assert!(step(&mut zone, 1, buy(BOOTS_OFFER, 2)).is_empty());
    let player = zone.snapshot().unwrap().players.remove(0);
    assert_eq!(player.copper, 0);
    assert_eq!(player.inventory.slots()[2], stack(BOOTS, 1));
    assert_eq!(player.inventory.slots()[3], stack(BOOTS, 1));
}

#[test]
fn every_refusal_leaves_bag_copper_and_revision_unchanged() {
    mmorpg_greyhaven::install();
    let mut full = [stack(FUR, 20); INVENTORY_SLOTS];
    full[0] = stack(DAGGER, 1);
    let vendor = Some(EntityRef::Npc(VENDOR));
    let cases: Vec<RefusalCase> = vec![
        (
            [-300, 0],
            starter_bag(),
            11,
            None,
            buy(BOOTS_OFFER, 1),
            ErrorCode::NotEnoughMoney,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            30,
            None,
            buy(BOOTS_OFFER, 3),
            ErrorCode::NotEnoughMoney,
            vendor,
        ),
        // 12 × 65 535 = 786 420 copper is computed without overflow.
        (
            [-300, 0],
            starter_bag(),
            786_419,
            None,
            buy(BOOTS_OFFER, u16::MAX),
            ErrorCode::NotEnoughMoney,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            u32::MAX,
            None,
            buy(BOOTS_OFFER, u16::MAX),
            ErrorCode::InventoryFull,
            vendor,
        ),
        (
            [-300, 0],
            full,
            99,
            None,
            buy(SHORTSWORD_OFFER, 1),
            ErrorCode::InventoryFull,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            99,
            None,
            buy(BOOTS_OFFER, 0),
            ErrorCode::InvalidInventoryMove,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            99,
            None,
            buy(9, 1),
            ErrorCode::InvalidVendor,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            99,
            None,
            buy(u32::MAX, 1),
            ErrorCode::InvalidVendor,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            99,
            None,
            ZoneCommand::BuyItem {
                npc: GUARD,
                offer: 0,
                quantity: 1,
            },
            ErrorCode::InvalidVendor,
            Some(EntityRef::Npc(GUARD)),
        ),
        (
            [-300, 0],
            starter_bag(),
            99,
            None,
            ZoneCommand::SellItem {
                npc: NpcId::new(99),
                bag_slot: 0,
                quantity: 1,
            },
            ErrorCode::InvalidVendor,
            Some(EntityRef::Npc(NpcId::new(99))),
        ),
        // Reach is inclusive: one unit beyond 5 m is out of range.
        (
            [-VENDOR_REACH_UNITS - 1, 0],
            starter_bag(),
            99,
            None,
            buy(BOOTS_OFFER, 1),
            ErrorCode::OutOfRange,
            vendor,
        ),
        (
            [-VENDOR_REACH_UNITS - 1, 0],
            starter_bag(),
            0,
            None,
            sell(0, 1),
            ErrorCode::OutOfRange,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            0,
            None,
            sell(2, 1),
            ErrorCode::InvalidInventoryMove,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            0,
            None,
            sell(16, 1),
            ErrorCode::InvalidInventoryMove,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            0,
            None,
            sell(0, 0),
            ErrorCode::InvalidInventoryMove,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            0,
            None,
            sell(0, 4),
            ErrorCode::InvalidInventoryMove,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            u32::MAX,
            None,
            sell(0, 1),
            ErrorCode::MoneyOverflow,
            vendor,
        ),
        (
            [-300, 0],
            starter_bag(),
            99,
            Some(0),
            buy(BOOTS_OFFER, 1),
            ErrorCode::YouAreDead,
            None,
        ),
        (
            [-300, 0],
            starter_bag(),
            99,
            Some(0),
            sell(0, 1),
            ErrorCode::YouAreDead,
            None,
        ),
    ];
    for (vendor_at, bag, copper, health, command, code, target) in cases {
        let mut zone = market(vendor_at, bag, copper, health);
        let before = zone.snapshot().unwrap().players.remove(0);
        let events = step(&mut zone, 1, command);
        assert_eq!(events, [ZoneEvent::Error { code, target }], "{command:?}");
        let after = zone.snapshot().unwrap().players.remove(0);
        assert_eq!(after.inventory, before.inventory, "{command:?}");
        assert_eq!(after.copper, before.copper, "{command:?}");
        assert_eq!(
            after.inventory_revision, before.inventory_revision,
            "{command:?}"
        );
    }
    // An exhausted bag revision refuses a trade that would otherwise succeed.
    let zone = near(starter_bag(), 30);
    let mut state = zone.snapshot().unwrap();
    state.players[0].inventory_revision = u64::MAX;
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    assert_eq!(
        step(&mut zone, 1, buy(BOOTS_OFFER, 1)),
        [ZoneEvent::Error {
            code: ErrorCode::InvalidInventoryMove,
            target: Some(EntityRef::Npc(VENDOR))
        }]
    );
    assert_eq!(zone.snapshot().unwrap().players[0].copper, 30);
}

#[test]
fn content_without_vendors_refuses_every_trade_and_binding_is_validated() {
    mmorpg_greyhaven::install();
    let plain = arena::arena(
        vec![],
        vec![],
        vec![npc(VENDOR, NpcRole::Vendor, [-300, 0])],
    );
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&plain)).unwrap();
    zone.add_player(1).unwrap();
    assert_eq!(
        step(&mut zone, 1, sell(0, 1)),
        [ZoneEvent::Error {
            code: ErrorCode::InvalidVendor,
            target: Some(EntityRef::Npc(VENDOR))
        }]
    );
    let base = ZoneContent::clone(&plain);
    assert!(
        base.clone()
            .with_vendors(vec![(GUARD, starter_vendor_stock())])
            .is_err()
    );
    assert!(
        base.clone()
            .with_vendors(vec![
                (VENDOR, starter_vendor_stock()),
                (VENDOR, starter_vendor_stock())
            ])
            .is_err()
    );
    let bound = base
        .clone()
        .with_vendors(vec![(VENDOR, starter_vendor_stock())])
        .unwrap();
    assert_ne!(bound.revision(), base.revision());
    assert_eq!(bound.rng_seed(), base.rng_seed());
    let cheaper = VendorStock::new(&[VendorOffer {
        item: BOOTS,
        price: 11,
        materials: &[],
        limit: None,
    }])
    .unwrap();
    let other = base.with_vendors(vec![(VENDOR, cheaper)]).unwrap();
    assert_ne!(other.revision(), bound.revision());
}

#[test]
fn vendor_stock_is_validated() {
    mmorpg_greyhaven::install();
    let offer = |item, price| VendorOffer {
        item: ItemId::new(item),
        price,
        materials: &[],
        limit: None,
    };
    assert_eq!(VendorStock::new(&[]), Err(VendorStockError::OfferCount));
    assert_eq!(
        VendorStock::new(&[offer(99, 1)]),
        Err(VendorStockError::UnknownItem)
    );
    assert_eq!(
        VendorStock::new(&[offer(0, 1)]),
        Err(VendorStockError::UnknownItem)
    );
    assert_eq!(
        VendorStock::new(&[offer(9, 0)]),
        Err(VendorStockError::FreeOffer)
    );
    assert_eq!(
        VendorStock::new(&[offer(9, 1), offer(9, 2)]),
        Err(VendorStockError::DuplicateItem)
    );
    let stock = starter_vendor_stock();
    assert_eq!(stock.offers().len(), 9);
    assert_eq!(stock.offer(DAGGER_OFFER), Some(offer(2, 4)));
    assert_eq!(stock.offer(BOOTS_OFFER), Some(offer(9, 12)));
    assert_eq!(stock.offer(2), Some(offer(8, 12)));
    assert_eq!(stock.offer(SHORTSWORD_OFFER), Some(offer(3, 25)));
    assert_eq!(stock.offer(8), Some(offer(23, 25)));
    assert_eq!(stock.offer(9), None);
    // Bram pays 15% of their 12 copper value for trousers (#1558).
    assert_eq!(stock.sale_price(TROUSERS), Some(1));
}

#[test]
fn greyhaven_binds_bram_tolliver_trader_maren_and_the_smith_as_its_vendors() {
    let content = greyhaven_vale::content();
    let [(npc, stock), (trader, trader_stock), (smith, smith_stock)] = content.vendors() else {
        panic!("three vendors");
    };
    assert_eq!(*npc, VENDOR);
    assert_eq!(content.npc(VENDOR).unwrap().role, NpcRole::Vendor);
    assert_eq!(stock, &starter_vendor_stock());
    // Fenford's trader (#826).
    assert_eq!(content.npc(*trader).unwrap().name, "Trader Maren");
    assert_eq!(content.npc(*trader).unwrap().role, NpcRole::Vendor);
    assert_eq!(trader_stock, &mmorpg_greyhaven::fenford_trader_stock());
    // The Outpost smith's recipe (#917).
    assert_eq!(content.npc(*smith).unwrap().name, "Smith Wulfric Hale");
    assert_eq!(smith_stock, &mmorpg_greyhaven::smith_stock());
}

#[test]
fn pending_trades_continue_exactly_after_canonical_recovery() {
    mmorpg_greyhaven::install();
    let mut original = near(starter_bag(), 40);
    original.apply_command(1, 1, buy(BOOTS_OFFER, 1)).unwrap();
    original.apply_command(1, 2, sell(0, 3)).unwrap();
    original
        .apply_command(1, 3, buy(SHORTSWORD_OFFER, 1))
        .unwrap();
    let state = original.snapshot().unwrap();
    assert_eq!(state.players[0].combat.intents.len(), 3);
    let mut recovered =
        ZoneSimulation::from_snapshot(state, Arc::clone(original.content())).unwrap();
    for _ in 0..3 {
        original.advance_tick().unwrap();
        recovered.advance_tick().unwrap();
        assert_eq!(recovered.snapshot().unwrap(), original.snapshot().unwrap());
    }
    let player = recovered.snapshot().unwrap().players.remove(0);
    // 40 − 12 + 3 = 31 covers the shortsword (25).
    assert_eq!(player.copper, 6);
    assert_eq!(player.inventory.slots()[0], stack(SHORTSWORD, 1));
    assert_eq!(player.inventory.slots()[2], stack(BOOTS, 1));
    // A stale or duplicate sequence cannot buy again.
    assert!(recovered.apply_command(1, 3, buy(BOOTS_OFFER, 1)).is_err());
}

#[test]
fn a_recovered_player_at_the_coordinate_limit_is_out_of_reach_without_overflow() {
    mmorpg_greyhaven::install();
    let zone = near(starter_bag(), 30);
    let mut state = zone.snapshot().unwrap();
    state.players[0].position =
        mmorpg_core::physics::from_units([i32::MIN + 100, 50, i32::MIN + 100]);
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    zone.apply_command(1, 1, buy(DAGGER_OFFER, 1)).unwrap();
    // The trade resolves before physics moves the far-away player.
    zone.advance_tick().unwrap();
    assert_eq!(
        zone.snapshot_for_player(1).unwrap().events,
        [ZoneEvent::Error {
            code: ErrorCode::OutOfRange,
            target: Some(EntityRef::Npc(VENDOR))
        }]
    );
    assert_eq!(zone.snapshot().unwrap().players[0].copper, 30);
}

/// A quest's lent arms and supplies (#1019) are worth nothing to a vendor: the sale is refused
/// with its reason and changes nothing, so accepting, selling and abandoning a quest that hands
/// them out again never mints copper.
#[test]
fn a_vendor_refuses_lent_trial_arms_and_quest_supplies() {
    mmorpg_greyhaven::install();
    const TRIAL_BLADE: ItemId = ItemId::new(36);
    const CLEAN_BANDAGE: ItemId = ItemId::new(39);
    let mut bag = [None; INVENTORY_SLOTS];
    bag[0] = stack(TRIAL_BLADE, 1);
    bag[1] = stack(CLEAN_BANDAGE, 1);
    bag[2] = stack(FUR, 1);
    let mut zone = near(bag, 30);
    let before = zone.snapshot().unwrap().players.remove(0);
    for (sequence, slot) in [(1, 0), (2, 1)] {
        assert_eq!(
            step(&mut zone, sequence, sell(slot, 1)),
            vec![ZoneEvent::Error {
                code: ErrorCode::NotSellable,
                target: Some(EntityRef::Npc(VENDOR)),
            }],
            "bag slot {slot}"
        );
    }
    let player = zone.snapshot().unwrap().players.remove(0);
    assert_eq!(player.inventory, before.inventory);
    assert_eq!(player.copper, 30);
    assert_eq!(player.inventory_revision, before.inventory_revision);
    // Plain loot beside them still sells.
    assert!(step(&mut zone, 3, sell(2, 1)).is_empty());
    let player = zone.snapshot().unwrap().players.remove(0);
    assert_eq!(player.copper, 30 + bram_pays(FUR));
}

/// Each vendor charges and pays its own prices (#1558): Bram sells boots at their value of 12 and
/// Trader Maren smoked eel a quarter over its 4 (#1655), the same ore fetches Bram one copper a
/// piece and Maren two, and the smith refuses the grain sack Bram buys, with its reason and
/// nothing changed.
#[test]
fn two_vendors_buy_and_sell_the_same_goods_at_their_own_prices() {
    mmorpg_greyhaven::install();
    const TRADER: NpcId = NpcId::new(42);
    const SMITH: NpcId = NpcId::new(43);
    const ORE: ItemId = mmorpg_core::IRON_ORE;
    const GRAIN: ItemId = ItemId::new(20);
    let content = ZoneContent::clone(&arena::arena(
        vec![],
        vec![],
        vec![
            npc(VENDOR, NpcRole::Vendor, [-300, 0]),
            npc(TRADER, NpcRole::Vendor, [0, -300]),
            npc(SMITH, NpcRole::Vendor, [-250, -250]),
        ],
    ))
    .with_vendors(vec![
        (VENDOR, starter_vendor_stock()),
        (TRADER, fenford_trader_stock()),
        (SMITH, smith_stock()),
    ])
    .unwrap();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::new(content)).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    let mut bag = [None; INVENTORY_SLOTS];
    bag[0] = stack(ORE, 4);
    bag[1] = stack(ORE, 4);
    bag[2] = stack(GRAIN, 1);
    state.players[0].inventory = Inventory::from_slots(bag);
    state.players[0].copper = 30;
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    let copper = |zone: &ZoneSimulation| zone.snapshot().unwrap().players[0].copper;
    let buy_boots = |npc| ZoneCommand::BuyItem {
        npc,
        offer: 0,
        quantity: 1,
    };
    let sell = |npc, bag_slot| ZoneCommand::SellItem {
        npc,
        bag_slot,
        quantity: 4,
    };

    // Bram lists Worn Boots second at their value; Maren lists smoked eel first, a quarter over.
    let bram_boots = ZoneCommand::BuyItem {
        npc: VENDOR,
        offer: BOOTS_OFFER,
        quantity: 1,
    };
    assert!(step(&mut zone, 1, bram_boots).is_empty());
    assert_eq!(copper(&zone), 18);
    assert!(step(&mut zone, 2, buy_boots(TRADER)).is_empty());
    assert_eq!(copper(&zone), 13);

    assert!(step(&mut zone, 3, sell(VENDOR, 0)).is_empty());
    assert_eq!(copper(&zone), 13 + 4);
    assert!(step(&mut zone, 4, sell(TRADER, 1)).is_empty());
    assert_eq!(copper(&zone), 17 + 4 * 2);

    let before = zone.snapshot().unwrap().players.remove(0);
    let refused = ZoneCommand::SellItem {
        npc: SMITH,
        bag_slot: 2,
        quantity: 1,
    };
    assert_eq!(
        step(&mut zone, 5, refused),
        [ZoneEvent::Error {
            code: ErrorCode::NotSellable,
            target: Some(EntityRef::Npc(SMITH)),
        }]
    );
    let after = zone.snapshot().unwrap().players.remove(0);
    assert_eq!(
        (after.inventory, after.copper, after.inventory_revision),
        (before.inventory, before.copper, before.inventory_revision)
    );
    let grain = ZoneCommand::SellItem {
        npc: VENDOR,
        bag_slot: 2,
        quantity: 1,
    };
    assert!(step(&mut zone, 6, grain).is_empty());
    assert_eq!(copper(&zone), 25 + 2);
}
