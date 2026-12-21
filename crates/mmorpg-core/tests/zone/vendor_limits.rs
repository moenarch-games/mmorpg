//! Vendor stock limits (#1589): a per-player offer counts each character's purchases, a global
//! one the vendor's whole stock, both refill on the zone clock's period boundaries without any
//! ticked work, and the counts are canonical, so recovery keeps them.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CharacterId, ErrorCode, INVENTORY_SLOTS, Inventory, ItemId, LimitScope, Npc, NpcId, NpcRole,
    OfferLimit, TICK_HZ, VendorLimitView, VendorOffer, VendorStock, VendorStockError, ZoneCommand,
    ZoneContent, ZoneEvent, ZoneId, ZoneSimulation,
};
use support::arena;

const BOOTS: ItemId = ItemId::new(9);
const TROUSERS: ItemId = ItemId::new(8);
const TUNIC: ItemId = ItemId::new(7);
const VENDOR: NpcId = NpcId::new(3);
/// Offer 0: one pair of boots per character a minute.
const PER_PLAYER: u32 = 0;
/// Offer 1: two pairs of trousers a minute for everyone.
const GLOBAL: u32 = 1;
/// Offer 2: tunics without limit.
const UNLIMITED: u32 = 2;
const MINUTE: u32 = 60 * TICK_HZ as u32;

fn limit(scope: LimitScope, count: u16) -> Option<OfferLimit> {
    Some(OfferLimit {
        scope,
        count,
        refill_ticks: MINUTE,
    })
}

fn stock() -> VendorStock {
    VendorStock::new(&[
        VendorOffer {
            item: BOOTS,
            price: 1,
            materials: &[],
            limit: limit(LimitScope::PerPlayer, 1),
        },
        VendorOffer {
            item: TROUSERS,
            price: 1,
            materials: &[],
            limit: limit(LimitScope::Global, 2),
        },
        VendorOffer {
            item: TUNIC,
            price: 1,
            materials: &[],
            limit: None,
        },
    ])
    .unwrap()
}

/// An arena with the vendor beside two players, each with copper to spare; player 1 is bound to
/// a durable character, player 2 plays without one.
fn market() -> ZoneSimulation {
    let content = ZoneContent::clone(&arena::arena(
        vec![],
        vec![],
        vec![Npc {
            role: NpcRole::Vendor,
            ..arena::npc(VENDOR.get(), [-300, 0])
        }],
    ))
    .with_vendors(vec![(VENDOR, stock())])
    .unwrap();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::new(content)).unwrap();
    zone.add_player(1).unwrap();
    zone.add_player(2).unwrap();
    let mut state = zone.snapshot().unwrap();
    let at = state.players[0].position;
    for player in &mut state.players {
        player.inventory = Inventory::from_slots([None; INVENTORY_SLOTS]);
        player.copper = 100;
    }
    state.players[0].character = Some(CharacterId::new("limit-buyer").unwrap());
    state.players[1].position = [at[0], at[1], at[2] + 100.0];
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

fn buy(zone: &mut ZoneSimulation, player: u32, sequence: u32, offer: u32, quantity: u16) {
    zone.apply_command(
        player,
        sequence,
        ZoneCommand::BuyItem {
            npc: VENDOR,
            offer,
            quantity,
        },
    )
    .unwrap();
}

fn refusals(zone: &ZoneSimulation, player: u32) -> Vec<ErrorCode> {
    zone.snapshot_for_player(player)
        .unwrap()
        .events
        .into_iter()
        .filter_map(|event| match event {
            ZoneEvent::Error { code, .. } => Some(code),
            _ => None,
        })
        .collect()
}

fn copper(zone: &ZoneSimulation, player: u32) -> u32 {
    zone.snapshot_for_player(player).unwrap().viewer.copper
}

fn views(zone: &ZoneSimulation, player: u32) -> Vec<VendorLimitView> {
    zone.snapshot_for_player(player)
        .unwrap()
        .viewer
        .vendor_limits
}

/// Advances to the first tick of the next refill period.
fn next_period(zone: &mut ZoneSimulation) {
    let boundary = (zone.current_tick() / u64::from(MINUTE) + 1) * u64::from(MINUTE);
    while zone.current_tick() < boundary {
        zone.advance_tick().unwrap();
    }
}

#[test]
fn a_per_player_offer_counts_each_character_and_refills_each_period() {
    mmorpg_greyhaven::install();
    let mut zone = market();
    buy(&mut zone, 1, 1, PER_PLAYER, 1);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 1), []);
    assert_eq!(copper(&zone, 1), 99);
    let refills_at = (zone.current_tick() / u64::from(MINUTE) + 1) * u64::from(MINUTE);
    assert_eq!(
        views(&zone, 1),
        [VendorLimitView {
            npc: VENDOR,
            offer: PER_PLAYER,
            sold: 1,
            refills_at,
        }]
    );
    // The other player's allowance is its own, and it sees nothing of player 1's.
    assert_eq!(views(&zone, 2), []);
    buy(&mut zone, 2, 1, PER_PLAYER, 1);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 2), []);

    // A second pair this period is refused, and changes nothing.
    buy(&mut zone, 1, 2, PER_PLAYER, 1);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 1), [ErrorCode::PurchaseLimit]);
    assert_eq!(copper(&zone, 1), 99);
    // Asking for more than the limit at once is refused whole.
    let mut fresh = market();
    buy(&mut fresh, 1, 1, PER_PLAYER, 2);
    fresh.advance_tick().unwrap();
    assert_eq!(refusals(&fresh, 1), [ErrorCode::PurchaseLimit]);
    assert_eq!(copper(&fresh, 1), 100);

    // The next period refills it on access: nothing ticked, the count is simply spent.
    next_period(&mut zone);
    buy(&mut zone, 1, 3, PER_PLAYER, 1);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 1), []);
    assert_eq!(copper(&zone, 1), 98);
}

#[test]
fn a_global_offer_is_shared_by_everyone_and_restocks_each_period() {
    mmorpg_greyhaven::install();
    let mut zone = market();
    buy(&mut zone, 1, 1, PER_PLAYER, 1);
    buy(&mut zone, 1, 2, GLOBAL, 1);
    buy(&mut zone, 2, 1, GLOBAL, 1);
    zone.advance_tick().unwrap();
    assert_eq!((refusals(&zone, 1), refusals(&zone, 2)), (vec![], vec![]));
    // Both see the shared count; player 1 its own boots beside it.
    assert_eq!(views(&zone, 1).len(), 2);
    for player in [1, 2] {
        let global = views(&zone, player)
            .into_iter()
            .find(|view| view.offer == GLOBAL);
        assert_eq!(global.map(|view| view.sold), Some(2));
    }
    buy(&mut zone, 2, 2, GLOBAL, 1);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 2), [ErrorCode::SoldOut]);
    assert_eq!(copper(&zone, 2), 99);
    // Unlimited offers stay unlimited.
    buy(&mut zone, 2, 3, UNLIMITED, 3);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 2), []);

    next_period(&mut zone);
    buy(&mut zone, 2, 4, GLOBAL, 2);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 2), []);
    // Counting the new period dropped every spent one: player 1's boots and the old trousers.
    let sales = zone.snapshot().unwrap().vendor_sales;
    assert_eq!(sales.len(), 1);
    assert_eq!((sales[0].offer, sales[0].sold), (GLOBAL, 2));
}

#[test]
fn counts_survive_recovery_and_a_characters_logout() {
    mmorpg_greyhaven::install();
    let mut zone = market();
    buy(&mut zone, 1, 1, PER_PLAYER, 1);
    buy(&mut zone, 2, 1, GLOBAL, 2);
    zone.advance_tick().unwrap();
    let state = zone.snapshot().unwrap();
    assert_eq!(state.vendor_sales.len(), 2);

    // Recovery restores the counts exactly.
    let mut recovered =
        ZoneSimulation::from_snapshot(state.clone(), Arc::clone(zone.content())).unwrap();
    assert_eq!(recovered.snapshot().unwrap(), state);
    buy(&mut recovered, 1, 2, PER_PLAYER, 1);
    buy(&mut recovered, 1, 3, GLOBAL, 1);
    recovered.advance_tick().unwrap();
    assert_eq!(
        refusals(&recovered, 1),
        [ErrorCode::PurchaseLimit, ErrorCode::SoldOut]
    );

    // The character logs out and back in as a new session: the vendor remembers it.
    assert!(zone.remove_player(1));
    zone.add_player(3).unwrap();
    let mut state = zone.snapshot().unwrap();
    let at = state.players[0].position;
    let returning = state.players.iter_mut().find(|p| p.player_id == 3).unwrap();
    returning.character = Some(CharacterId::new("limit-buyer").unwrap());
    returning.copper = 100;
    returning.position = [at[0], at[1], at[2] - 100.0];
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    buy(&mut zone, 3, 1, PER_PLAYER, 1);
    zone.advance_tick().unwrap();
    assert_eq!(refusals(&zone, 3), [ErrorCode::PurchaseLimit]);
}

#[test]
fn restored_counts_and_authored_limits_are_validated() {
    mmorpg_greyhaven::install();
    let zone = market();
    let mut state = zone.snapshot().unwrap();
    let sale = |offer, buyer, sold| mmorpg_core::VendorSale {
        npc: VENDOR,
        offer,
        buyer,
        window: 0,
        sold,
    };
    let session = Some(mmorpg_core::Buyer::Session(2));
    for invalid in [
        // An unlimited offer, a global count naming a buyer, a per-player one without, more
        // than the limit, none, and a period after the snapshot's.
        sale(UNLIMITED, None, 1),
        sale(GLOBAL, session.clone(), 1),
        sale(PER_PLAYER, None, 1),
        sale(GLOBAL, None, 3),
        sale(GLOBAL, None, 0),
        mmorpg_core::VendorSale {
            window: 1,
            ..sale(GLOBAL, None, 1)
        },
    ] {
        state.vendor_sales = vec![invalid];
        assert!(ZoneSimulation::from_snapshot(state.clone(), Arc::clone(zone.content())).is_err());
    }
    state.vendor_sales = vec![sale(GLOBAL, None, 1), sale(GLOBAL, None, 1)];
    assert!(ZoneSimulation::from_snapshot(state.clone(), Arc::clone(zone.content())).is_err());
    state.vendor_sales = vec![sale(GLOBAL, None, 2), sale(PER_PLAYER, session, 1)];
    assert!(ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).is_ok());

    let limited = |count, refill_ticks| {
        VendorStock::new(&[VendorOffer {
            item: BOOTS,
            price: 1,
            materials: &[],
            limit: Some(OfferLimit {
                scope: LimitScope::Global,
                count,
                refill_ticks,
            }),
        }])
    };
    assert!(limited(1, MINUTE).is_ok());
    for (count, refill_ticks) in [(0, MINUTE), (1000, MINUTE), (1, 0), (1, u32::MAX)] {
        assert_eq!(
            limited(count, refill_ticks),
            Err(VendorStockError::InvalidLimit)
        );
    }
}
