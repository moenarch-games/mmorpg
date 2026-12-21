//! An outflank objective (#1019) counts only a final blow struck from outside the creature's
//! front arc. Moved from `combat.rs`'s unit tests (#1633).
use std::sync::Arc;

use mmorpg_core::{
    CreatureId, EntityRef, MAX_QUEST_OBJECTIVES, QuestEntry, QuestId, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, quests};

/// A zone with player 1 on *The River's Teeth* (#1019) standing `offset` units from crayfish
/// `id`, which it tapped and which faces north.
fn struck_from(id: CreatureId, offset: [i32; 2]) -> ZoneSimulation {
    let content = greyhaven_vale::content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    let at = content
        .creature_spawns()
        .iter()
        .find(|spawn| spawn.id == id)
        .unwrap()
        .position;
    let mut state = zone.snapshot().unwrap();
    let [x, z] = [at[0] + offset[0], at[1] + offset[1]];
    let y = content.definition().ground_at(x, z) + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1];
    state.players[0].position = mmorpg_core::physics::from_units([x, y, z]);
    // The quest on the log, with what unlocks it turned in so the snapshot validates.
    let teeth = quests::quest_named("The River's Teeth");
    let log = &mut state.players[0].quests;
    let mut before: Vec<QuestId> = Vec::new();
    let mut pending = vec![teeth];
    while let Some(id) = pending.pop() {
        let quest = content.quest(id).unwrap();
        for &earlier in quest.prerequisite.iter().chain(&quest.requires) {
            if !before.contains(&earlier) {
                before.push(earlier);
                pending.push(earlier);
            }
        }
    }
    log.completed.extend(before);
    log.entries.push(QuestEntry {
        quest: teeth,
        progress: [0; MAX_QUEST_OBJECTIVES],
    });
    let creature = state
        .creatures
        .iter_mut()
        .find(|creature| creature.creature_id == id)
        .unwrap();
    creature.facing = 32_768;
    creature.tapped_by = Some(1);
    ZoneSimulation::from_snapshot(state, content).unwrap()
}

fn progress(zone: &ZoneSimulation) -> u8 {
    zone.snapshot().unwrap().players[0].quests.entries[0].progress[0]
}

#[test]
fn only_a_final_blow_from_outside_the_front_arc_counts_for_an_outflank() {
    let crayfish = CreatureId::new(3_160);
    // From in front of a crayfish facing north, the kill is no flank …
    let mut zone = struck_from(crayfish, [0, -150]);
    zone.kill_creature(crayfish, Some(EntityRef::Player(1)))
        .unwrap();
    assert_eq!(progress(&zone), 0);
    // … from its side or its back it is; one without a striker never is.
    for offset in [[150, 0], [-150, 0], [0, 150]] {
        let mut zone = struck_from(crayfish, offset);
        zone.kill_creature(crayfish, Some(EntityRef::Player(1)))
            .unwrap();
        assert_eq!(progress(&zone), 1, "{offset:?}");
    }
    let mut zone = struck_from(crayfish, [150, 0]);
    zone.kill_creature(crayfish, None).unwrap();
    assert_eq!(progress(&zone), 0);
}
