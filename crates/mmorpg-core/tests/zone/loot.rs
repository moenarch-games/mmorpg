use mmorpg_core::{
    CreatureTemplateId, ItemId, LootOutcome, LootRolls, LootTable, LootTableError,
    MAX_LOOT_OUTCOMES, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::{greyhaven_vale, loot_table};

const FUR: ItemId = ItemId::new(1);
const DAGGER: ItemId = ItemId::new(2);

fn item(weight: u16, id: ItemId, quantity: [u16; 2]) -> LootOutcome {
    LootOutcome::Item {
        weight,
        item: id,
        quantity,
    }
}

#[test]
fn invalid_authored_tables_fail_before_rolling() {
    mmorpg_greyhaven::install();
    let none = LootOutcome::Nothing { weight: 1 };
    assert_eq!(MAX_LOOT_OUTCOMES, 4);
    for (money, outcomes, expected) in [
        ([2, 1], vec![none], LootTableError::InvalidMoneyRange),
        ([0, 1], vec![], LootTableError::InvalidOutcomes),
        ([0, 1], vec![none; 5], LootTableError::InvalidOutcomes),
        (
            [0, 1],
            vec![LootOutcome::Nothing { weight: 0 }],
            LootTableError::InvalidWeight,
        ),
        (
            [0, 1],
            vec![item(0, FUR, [1, 1])],
            LootTableError::InvalidWeight,
        ),
        (
            [0, 1],
            vec![item(1, ItemId::new(0), [1, 1])],
            LootTableError::UnknownItem,
        ),
        (
            [0, 1],
            vec![item(1, ItemId::new(u32::MAX), [1, 1])],
            LootTableError::UnknownItem,
        ),
        (
            [0, 1],
            vec![item(1, FUR, [0, 1])],
            LootTableError::InvalidQuantity,
        ),
        (
            [0, 1],
            vec![item(1, FUR, [2, 1])],
            LootTableError::InvalidQuantity,
        ),
        (
            [0, 1],
            vec![item(1, FUR, [1, 21])],
            LootTableError::InvalidQuantity,
        ),
        (
            [0, 1],
            vec![item(1, DAGGER, [1, 2])],
            LootTableError::InvalidQuantity,
        ),
    ] {
        assert_eq!(LootTable::new(money, &outcomes), Err(expected));
    }
}

#[test]
fn weighted_buckets_and_inclusive_ranges_have_exact_boundaries() {
    mmorpg_greyhaven::install();
    let table = LootTable::new(
        [10, 12],
        &[
            LootOutcome::Nothing { weight: 2 },
            item(1, DAGGER, [1, 1]),
            item(3, FUR, [2, 4]),
        ],
    )
    .unwrap();
    let expected = [
        None,
        None,
        Some((DAGGER, 1)),
        Some((FUR, 4)),
        Some((FUR, 4)),
        Some((FUR, 4)),
    ];
    for (bucket, expected) in (0..6).zip(expected) {
        let rolls = LootRolls {
            money: 2,
            outcome: bucket,
            quantity: 2,
        };
        let result = table.roll(rolls);
        assert_eq!(result.money, 12);
        assert_eq!(
            result.item.map(|stack| (stack.item(), stack.quantity())),
            expected
        );
        assert_eq!(
            table.roll(LootRolls {
                outcome: bucket + 6,
                ..rolls
            }),
            result
        );
    }
    for (roll, expected_money) in [(0, 10), (1, 11), (2, 12), (3, 10), (u32::MAX, 10)] {
        assert_eq!(
            table
                .roll(LootRolls {
                    money: roll,
                    outcome: 0,
                    quantity: 0
                })
                .money,
            expected_money
        );
    }
    for (roll, expected_quantity) in [(0, 2), (1, 3), (2, 4), (3, 2), (u32::MAX, 2)] {
        assert_eq!(
            table
                .roll(LootRolls {
                    money: 0,
                    outcome: 3,
                    quantity: roll
                })
                .item
                .unwrap()
                .quantity(),
            expected_quantity
        );
    }
}

#[test]
fn extreme_money_ranges_and_weights_never_overflow() {
    mmorpg_greyhaven::install();
    let table = LootTable::new(
        [0, u32::MAX],
        &[LootOutcome::Nothing { weight: u16::MAX }; 4],
    )
    .unwrap();
    for roll in [0, 1, u32::MAX - 1, u32::MAX] {
        let result = table.roll(LootRolls {
            money: roll,
            outcome: roll,
            quantity: roll,
        });
        assert_eq!(result.money, roll);
        assert_eq!(result.item, None);
    }
    let single = LootTable::new([u32::MAX, u32::MAX], &[item(1, FUR, [20, 20])]).unwrap();
    let result = single.roll(LootRolls {
        money: u32::MAX,
        outcome: u32::MAX,
        quantity: u32::MAX,
    });
    assert_eq!(result.money, u32::MAX);
    assert_eq!(result.item.unwrap().quantity(), 20);
}

#[test]
fn starter_tables_are_pinned_and_cover_every_hosted_template() {
    let gear = |id| item(1, ItemId::new(id), [1, 1]);
    let nothing = |weight| LootOutcome::Nothing { weight };
    let rows = [
        (
            [0, 2],
            vec![item(3, FUR, [1, 2]), LootOutcome::Nothing { weight: 1 }],
        ),
        (
            [0, 3],
            vec![item(1, FUR, [1, 1]), LootOutcome::Nothing { weight: 1 }],
        ),
        (
            [0, 1],
            vec![item(1, FUR, [1, 1]), LootOutcome::Nothing { weight: 3 }],
        ),
        // Field marauders carry the militia spear (#918).
        ([2, 6], vec![gear(2), gear(23), gear(9), nothing(6)]),
        ([1, 4], vec![LootOutcome::Nothing { weight: 1 }]),
        ([4, 9], vec![gear(2), gear(3), gear(7), nothing(3)]),
        // Garrick Redbrand: his own cleaver, twice as likely as each other piece (#918).
        (
            [25, 35],
            vec![gear(4), gear(5), gear(6), item(2, ItemId::new(27), [1, 1])],
        ),
        ([4, 9], vec![gear(2), gear(7), gear(9), nothing(3)]),
        // The hill ogre (#297).
        (
            [8, 16],
            vec![gear(5), gear(8), item(1, FUR, [1, 2]), nothing(3)],
        ),
        // The Redbrand Brute (#160).
        ([8, 14], vec![gear(5), gear(3), gear(7), nothing(3)]),
        // The beasts of #889: a bear's pelt, a spider's nothing, a lurker's hide.
        ([2, 6], vec![item(4, FUR, [2, 3]), nothing(1)]),
        ([0, 2], vec![nothing(1)]),
        ([1, 3], vec![item(1, FUR, [1, 1]), nothing(2)]),
        // Old Scarback (#913): always a pelt, often boots.
        (
            [20, 30],
            vec![item(3, FUR, [3, 5]), item(2, ItemId::new(9), [1, 1])],
        ),
        // The Forest Lynx (#989): usually its pelt.
        ([1, 4], vec![item(3, FUR, [1, 1]), nothing(1)]),
        // The Marsh Adder (#990): a little coin.
        ([1, 4], vec![nothing(1)]),
        // The Cave Bat (#995): a little coin.
        ([1, 4], vec![nothing(1)]),
        // The River Crayfish (#996, #1655): a little more coin, its tail or its claw.
        (
            [2, 6],
            vec![
                item(2, ItemId::new(59), [1, 1]),
                item(1, ItemId::new(58), [1, 1]),
                nothing(2),
            ],
        ),
        // The Southwood Stag (#997): usually its hide.
        ([1, 4], vec![item(3, FUR, [1, 2]), nothing(1)]),
        // The Redbrand Courier (#1019): coin, no gear.
        ([4, 9], vec![nothing(1)]),
        // The Shrine Warden (#1019): an elite's purse and, often, a Pine Buckler.
        ([20, 30], vec![item(1, ItemId::new(5), [1, 1]), nothing(1)]),
        // Barrowdown's Grave Robber (#1019): a little coin; the torc is the quest's.
        ([2, 6], vec![nothing(1)]),
        // The Downs supply patrol's Redbrand Packbearer (#1019): coin; the pouch is the quest's.
        ([3, 8], vec![nothing(1)]),
        // The Millbrook Badger (#998): usually its pelt.
        ([1, 3], vec![item(2, FUR, [1, 1]), nothing(1)]),
        // The Highland Ram (#999): usually its fleece.
        ([1, 4], vec![item(3, FUR, [1, 2]), nothing(1)]),
        // The Bog Toad (#1000): a little coin.
        ([1, 4], vec![nothing(1)]),
        // Westmere's Old Tarnjaw (#1019): a little more coin.
        ([4, 9], vec![nothing(1)]),
        // The rares (#1388): always their named piece and an elite's purse.
        ([20, 30], vec![gear(56)]),
        ([25, 35], vec![gear(57)]),
        // The courtyard partner, horn scout and patrol raider reward the lesson, not loot.
        ([0, 0], vec![nothing(1)]),
        ([0, 0], vec![nothing(1)]),
        ([0, 0], vec![nothing(1)]),
    ];
    let content = greyhaven_vale::content();
    // Breakable props (#288) drop nothing and have no table.
    let creatures: Vec<_> = content
        .creature_templates()
        .iter()
        .filter(|template| template.prop().is_none())
        .collect();
    assert_eq!(creatures.len(), rows.len());
    for (template, (money, outcomes)) in creatures.into_iter().zip(rows) {
        let table = loot_table(template.id).unwrap();
        assert_eq!(table.money_range(), money);
        assert_eq!(table.outcomes(), outcomes);
        assert_eq!(*table, LootTable::new(money, &outcomes).unwrap());
    }
    for unknown in [0, 9, 14, 16, u32::MAX] {
        assert!(loot_table(CreatureTemplateId::new(unknown)).is_none());
    }
}

#[test]
fn supplied_rolls_repeat_with_valid_rewards_and_do_not_touch_live_zone_state() {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(5), greyhaven_vale::content()).unwrap();
    zone.add_player(1).unwrap();
    let before = zone.snapshot().unwrap();
    for template in zone.content().creature_templates() {
        let Some(table) = loot_table(template.id) else {
            assert!(template.prop().is_some(), "only props drop nothing");
            continue;
        };
        for money in [0, 1, 7, u32::MAX] {
            for outcome in [0, 1, 7, u32::MAX] {
                for quantity in [0, 1, 7, u32::MAX] {
                    let rolls = LootRolls {
                        money,
                        outcome,
                        quantity,
                    };
                    let result = table.roll(rolls);
                    assert_eq!(result, table.roll(rolls));
                    assert!(
                        (table.money_range()[0]..=table.money_range()[1]).contains(&result.money)
                    );
                    if let Some(stack) = result.item {
                        assert!(stack.quantity() > 0);
                        assert!(
                            stack.quantity()
                                <= mmorpg_core::item_template(stack.item()).unwrap().max_stack
                        );
                    }
                }
            }
        }
    }
    assert_eq!(zone.snapshot().unwrap(), before);
}
