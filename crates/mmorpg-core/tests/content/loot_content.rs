use std::sync::Arc;

use mmorpg_core::{
    CreatureTemplateId, ItemId, LootOutcome, LootTable, MAX_CREATURE_TEMPLATES, ZoneCommand,
    ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

const WOLF: CreatureTemplateId = CreatureTemplateId::new(1);
const BOAR: CreatureTemplateId = CreatureTemplateId::new(2);
const FUR: ItemId = ItemId::new(1);

fn table(money: [u32; 2], weight: u16, item: ItemId, quantity: [u16; 2]) -> LootTable {
    LootTable::new(
        money,
        &[
            LootOutcome::Nothing { weight: 3 },
            LootOutcome::Item {
                weight,
                item,
                quantity,
            },
        ],
    )
    .unwrap()
}

fn rule() -> LootTable {
    table([1, 3], 2, FUR, [1, 2])
}

// Hosted geometry and units without any loot binding: the colliders, the terrain and the
// static meshes (whose own triangles, not their bounds, keep the units clear, #1195).
fn unbound() -> ZoneContent {
    let current = greyhaven_vale::content();
    let definition = current.definition();
    let meshes = definition.static_meshes().to_vec();
    let colliders = definition
        .colliders()
        .iter()
        .filter(|collider| !meshes.iter().any(|mesh| mesh.id == collider.id))
        .cloned()
        .collect();
    ZoneContent::new(
        ZoneDefinition::with_spawn_grid(definition.gravity(), definition.spawn_grid(), colliders)
            .and_then(|geometry| geometry.with_terrain(definition.terrain().unwrap().clone()))
            .and_then(|geometry| geometry.with_static_meshes(meshes))
            .unwrap(),
        current.areas().clone(),
        current.creature_templates().to_vec(),
        current.creature_spawns().to_vec(),
        current.npcs().to_vec(),
        current.graveyard(),
    )
    .unwrap()
    .with_rng_seed(current.rng_seed())
}

fn bound(tables: Vec<(CreatureTemplateId, LootTable)>) -> ZoneContent {
    unbound().with_loot_tables(tables).unwrap()
}

#[test]
fn binding_orders_template_ids_and_keeps_missing_templates_explicit() {
    mmorpg_greyhaven::install();
    let first = bound(vec![(BOAR, rule()), (WOLF, rule())]);
    let second = bound(vec![(WOLF, rule()), (BOAR, rule())]);
    assert_eq!(first, second);
    assert_eq!(
        first
            .loot_tables()
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        [WOLF, BOAR]
    );
    assert_eq!(first.loot_table(WOLF), Some(&rule()));
    let reseeded = first.clone().with_rng_seed(7);
    assert_eq!(reseeded.loot_tables(), first.loot_tables());
    assert_eq!(reseeded.rng_seed(), 7);
    assert_ne!(reseeded.revision(), first.revision());
    assert_eq!(
        reseeded,
        unbound()
            .with_rng_seed(7)
            .with_loot_tables(vec![(WOLF, rule()), (BOAR, rule())])
            .unwrap(),
    );
    assert!(first.loot_table(CreatureTemplateId::new(3)).is_none());
    assert!(
        first
            .loot_table(CreatureTemplateId::new(u32::MAX))
            .is_none()
    );
    let empty = bound(vec![]);
    assert!(empty.loot_tables().is_empty());
    assert_ne!(empty.revision(), unbound().revision());
}

#[test]
fn malformed_bindings_fail_closed() {
    mmorpg_greyhaven::install();
    for tables in [
        vec![(WOLF, rule()), (WOLF, rule())],
        vec![(CreatureTemplateId::new(u32::MAX), rule())],
        vec![(WOLF, rule()); MAX_CREATURE_TEMPLATES + 1],
    ] {
        assert!(unbound().with_loot_tables(tables).is_err());
    }
}

#[test]
fn every_authored_reward_field_changes_identity_and_refuses_old_recovery() {
    mmorpg_greyhaven::install();
    let original = bound(vec![(WOLF, rule())]);
    let mut zone =
        ZoneSimulation::with_content(ZoneId::new(1), Arc::new(original.clone())).unwrap();
    zone.add_player(1).unwrap();
    zone.advance_tick().unwrap();
    let snapshot = zone.snapshot().unwrap();
    let mut reordered = rule().outcomes().to_vec();
    reordered.reverse();
    let variants = [
        bound(vec![(BOAR, rule())]),
        bound(vec![]),
        bound(vec![(WOLF, rule()), (BOAR, rule())]),
        bound(vec![(WOLF, table([0, 3], 2, FUR, [1, 2]))]),
        bound(vec![(WOLF, table([1, 4], 2, FUR, [1, 2]))]),
        bound(vec![(WOLF, table([1, 3], 1, FUR, [1, 2]))]),
        bound(vec![(WOLF, table([1, 3], 2, ItemId::new(2), [1, 1]))]),
        bound(vec![(WOLF, table([1, 3], 2, FUR, [2, 2]))]),
        bound(vec![(WOLF, table([1, 3], 2, FUR, [1, 3]))]),
        bound(vec![(
            WOLF,
            LootTable::new([1, 3], &[LootOutcome::Nothing { weight: 3 }]).unwrap(),
        )]),
        bound(vec![(WOLF, LootTable::new([1, 3], &reordered).unwrap())]),
        bound(vec![(
            WOLF,
            LootTable::new(
                [1, 3],
                &[
                    LootOutcome::Nothing { weight: 4 },
                    LootOutcome::Item {
                        weight: 2,
                        item: FUR,
                        quantity: [1, 2],
                    },
                ],
            )
            .unwrap(),
        )]),
        bound(vec![(
            WOLF,
            LootTable::new(
                [1, 3],
                &[
                    LootOutcome::Nothing { weight: 3 },
                    LootOutcome::Nothing { weight: 2 },
                ],
            )
            .unwrap(),
        )]),
    ];
    for changed in variants {
        assert_ne!(changed.revision(), original.revision());
        assert!(ZoneSimulation::from_snapshot(snapshot.clone(), Arc::new(changed)).is_err());
    }
    // Isolate item identity from the dagger's smaller quantity limit.
    assert_ne!(
        bound(vec![(WOLF, table([1, 3], 2, FUR, [1, 1]))]).revision(),
        bound(vec![(WOLF, table([1, 3], 2, ItemId::new(2), [1, 1]))]).revision(),
    );
    assert!(ZoneSimulation::from_snapshot(snapshot, Arc::new(original)).is_ok());
}

#[test]
fn opt_in_binding_preserves_live_content_and_complete_simulation_continuation() {
    let current = Arc::new(unbound());
    assert!(current.loot_tables().is_empty());
    let authored = Arc::new(bound(vec![(WOLF, rule())]));
    assert_eq!(current.rng_seed(), authored.rng_seed());
    let mut baseline = ZoneSimulation::with_content(ZoneId::new(1), current).unwrap();
    let mut candidate = ZoneSimulation::with_content(ZoneId::new(1), authored).unwrap();
    baseline.add_player(1).unwrap();
    candidate.add_player(1).unwrap();
    for sequence in 1..=u32::try_from(mmorpg_core::golden::t30(360)).unwrap() {
        let command = ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 0,
        };
        baseline.apply_command(1, sequence, command).unwrap();
        candidate.apply_command(1, sequence, command).unwrap();
        baseline.advance_tick().unwrap();
        candidate.advance_tick().unwrap();
        let expected = baseline.snapshot().unwrap();
        let mut actual = candidate.snapshot().unwrap();
        actual.content_revision = expected.content_revision;
        assert_eq!(
            actual, expected,
            "tick {sequence}: only content identity may differ"
        );
        let expected = baseline.snapshot_for_player(1).unwrap();
        let mut actual = candidate.snapshot_for_player(1).unwrap();
        actual.content_revision = expected.content_revision;
        assert_eq!(actual, expected);
    }
}
