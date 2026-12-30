//! The wolf crowd the `unit-frame` workloads of both unit adapters measure.
use std::sync::Arc;

use mmorpg_core::{
    CreatureFamily, EntityFlags, EntityKind, EntitySnapshot, ZoneContent, ZoneId, ZoneSimulation,
    ZoneSnapshot,
};

/// The projection of a viewer at the hub with `characters` wolves around it.
pub fn wolf_crowd(content: &Arc<ZoneContent>, characters: usize) -> ZoneSnapshot {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(content))
        .expect("the vale admits a zone");
    zone.add_player(1).expect("the viewer joins");
    let mut snapshot: ZoneSnapshot = zone.snapshot_for_player(1).expect("the viewer projects");
    let spawn = content
        .creature_spawns()
        .iter()
        .find(|spawn| {
            content
                .creature_template(spawn.template)
                .is_some_and(|template| template.family == CreatureFamily::Wolf)
        })
        .expect("the vale has wolves");
    let viewer = snapshot.entities[0].clone();
    let columns = 8;
    for index in 0..characters {
        let (column, row) = ((index % columns) as i32, (index / columns) as i32);
        snapshot.entities.push(EntitySnapshot {
            kind: EntityKind::Creature,
            id: spawn.id.get() + u32::try_from(index).expect("a small crowd") * 10_000,
            appearance: spawn.template.get(),
            position: [
                viewer.position[0] + 300 + column * 250,
                viewer.position[1],
                viewer.position[2] + (row - 4) * 250,
            ],
            velocity: [0; 3],
            facing: 0,
            level: 2,
            health_percent: 100,
            flags: EntityFlags::default(),
        });
    }
    snapshot
}
