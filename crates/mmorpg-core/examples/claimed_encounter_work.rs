//! Claim projection workload from the same authoritative index used by hosted recipients.
#[path = "../tests/support/arena.rs"]
mod arena;

use mmorpg_core::{CreatureAi, CreatureId, EntityRef, ThreatEntry, ZoneId, ZoneSimulation};

fn sample(viewers: u32) -> String {
    let content = arena::arena(
        vec![arena::wolf(100, [1, 1])],
        (1..=viewers)
            .map(|id| arena::spawn(id, arena::WOLF, [-150, id as i32 * 200]))
            .collect(),
        Vec::new(),
    );
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content.clone()).unwrap();
    for id in 1..=viewers {
        zone.add_player(id).unwrap();
    }
    let mut state = zone.snapshot().unwrap();
    for creature in &mut state.creatures {
        let id = creature.creature_id.get();
        creature.tapped_by = Some(id);
        creature.claimed_at = Some(state.tick);
        creature.ai = CreatureAi::Engaged;
        creature.threat = vec![ThreatEntry {
            entity: EntityRef::Player(id),
            threat: 1,
        }];
        state.players[id as usize - 1].position = [0., 90., id as f32 * 200.];
    }
    let zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    let mut largest_component_edges_read = 0;
    for viewer in 1..=viewers {
        let before = zone.encounter_work();
        let claim = zone
            .observable_claim(viewer, CreatureId::new(viewer), |_| true)
            .unwrap();
        assert_eq!(claim.anchor.get(), viewer);
        largest_component_edges_read = largest_component_edges_read
            .max(zone.encounter_work().component_edges_read - before.component_edges_read);
    }
    let work = zone.encounter_work();
    format!(
        r#"{{"dimensions":{{"viewers":{viewers}}},"metrics":{{"index_builds":{},"indexed_creatures":{},"indexed_sources":{},"largest_component_edges_read":{largest_component_edges_read}}}}}"#,
        work.index_builds, work.indexed_creatures, work.indexed_sources
    )
}

fn main() {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = [1, 8, 32].map(sample);
    println!(
        r#"{{"operations":[{{"id":"project-claimed-encounters","samples":[{}]}}]}}"#,
        samples.join(",")
    );
}
