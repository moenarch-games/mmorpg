//! The region's quests (#820): the Marshal sends a player out to Barrowdown, where the alewife
//! takes the turn-in and offers the next quest of her chain.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CharacterId, CharacterLocation, QuestEntry, QuestLog, QuestObjective, ZoneCommand, ZoneEvent,
    ZoneId, ZoneSimulation, item_template,
};
use mmorpg_greyhaven::greyhaven_vale::{self, quests};
use support::classes;

const GREYHAVEN: ZoneId = ZoneId::new(1);

struct Player {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Player {
    fn send(&mut self, command: ZoneCommand) -> Vec<ZoneEvent> {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(1).unwrap().events
    }

    /// Moves the player's body beside `npc`'s current placement, as walking there would.
    fn beside(&mut self, npc: mmorpg_core::NpcId) {
        let [x, z] = self.zone.npc_placement(npc).unwrap().position;
        let (x, z) = (x + 150, z + 150);
        let y = self.zone.content().definition().ground_at(x, z) + 90;
        let mut state = self.zone.snapshot().unwrap();
        state.players[0].position = [x as f32, y as f32, z as f32];
        let content = Arc::clone(self.zone.content());
        self.zone = ZoneSimulation::from_snapshot(state, content).unwrap();
        self.zone.advance_tick().unwrap();
    }

    fn log(&self) -> QuestLog {
        self.zone
            .capture_character(1, CharacterId::new("walker").unwrap())
            .unwrap()
            .quests
    }
}

/// A level 3 character who has finished *The Wolfrun Cart*, beside the Marshal.
fn walker() -> Player {
    walker_with(QuestLog {
        taught: Default::default(),
        entries: Vec::new(),
        completed: [quests::quest_named("The Wolfrun Cart")].into(),
        outcomes: Default::default(),
    })
}

/// A level 3 character with the saved quest `log`, beside the Marshal.
fn walker_with(log: QuestLog) -> Player {
    let mut donor = ZoneSimulation::with_content(GREYHAVEN, greyhaven_vale::content()).unwrap();
    donor.add_player(1).unwrap();
    let mut donor = classes::at_level(donor, 1, 3);
    donor
        .apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 0 })
        .unwrap();
    donor.advance_tick().unwrap();
    let mut record = donor
        .capture_character(1, CharacterId::new("walker").unwrap())
        .unwrap();
    record.quests = log;
    let content = greyhaven_vale::content();
    let [x, z] = content
        .npc(quests::npc_named("Marshal Elden Greywatch"))
        .unwrap()
        .position;
    record.location = CharacterLocation {
        zone_id: GREYHAVEN,
        position: [x + 100, 90, z + 100],
        facing: 0,
    };
    let mut zone = ZoneSimulation::with_content(GREYHAVEN, content).unwrap();
    zone.admit_character(1, &record).unwrap();
    zone.advance_tick().unwrap();
    Player { zone, sequence: 10 }
}

#[test]
fn the_marshal_sends_a_player_to_barrowdown_and_the_alewife_carries_on() {
    let mut player = walker();
    player.send(ZoneCommand::AcceptQuest {
        npc: quests::npc_named("Marshal Elden Greywatch"),
        quest: quests::quest_named("Word from the Downs").get(),
    });
    assert_eq!(
        player.log().entries,
        [QuestEntry {
            quest: quests::quest_named("Word from the Downs"),
            progress: [0, 0, 0],
        }]
    );
    // Arriving at Barrowdown beside Gwen completes the talk objective; she takes the turn-in.
    player.beside(quests::npc_named("Alewife Gwen Barrow"));
    player.send(ZoneCommand::CompleteQuest {
        npc: quests::npc_named("Alewife Gwen Barrow"),
        quest: quests::quest_named("Word from the Downs").get(),
        choice: 0,
    });
    let log = player.log();
    assert!(log.entries.is_empty(), "{log:?}");
    assert!(
        log.completed
            .contains(&quests::quest_named("Word from the Downs"))
    );
    // Her own chain opens.
    player.send(ZoneCommand::AcceptQuest {
        npc: quests::npc_named("Alewife Gwen Barrow"),
        quest: quests::quest_named("Raiders on the Downs").get(),
    });
    assert_eq!(
        player.log().entries.first().map(|entry| entry.quest),
        Some(quests::quest_named("Raiders on the Downs"))
    );
}

#[test]
fn every_region_quest_has_its_givers_items_and_creatures_in_the_region() {
    let content = greyhaven_vale::content();
    let region: Vec<_> = quests::quests()
        .into_iter()
        .filter(|quest| {
            (quests::quest_named("Word from the Downs").get()
                ..=quests::quest_named("The Shepherd's Wolves").get())
                .contains(&quest.id.get())
        })
        .collect();
    assert_eq!(region.len(), 20);
    for quest in &region {
        assert!(content.npc(quest.giver).is_some(), "{}", quest.name);
        assert!(content.npc(quest.ender).is_some(), "{}", quest.name);
        for objective in &quest.objectives {
            let template = match *objective {
                QuestObjective::Kill { template, .. } => template,
                QuestObjective::Collect { item, source, .. } => {
                    assert!(item_template(item).is_some(), "{}", quest.name);
                    source
                }
                _ => continue,
            };
            assert!(
                content
                    .creature_spawns()
                    .iter()
                    .any(|spawn| spawn.template == template),
                "{}: nothing to hunt",
                quest.name
            );
        }
    }
}

/// A character saved part-way through *Trouble in the Woods*, the first quest before #984, with
/// five of its six wolves slain, still loads: the admitting zone fits that progress to *The
/// Wolfrun Cart*, whose woods it plainly reached, while the cart's sacks still need fetching. One
/// who turned in both old wolf quests keeps them done and is still offered the Millbrook lead.
#[test]
fn characters_saved_under_the_old_wolf_quests_still_load() {
    let mut progress = [0; mmorpg_core::MAX_QUEST_OBJECTIVES];
    progress[0] = 5;
    let player = walker_with(QuestLog {
        taught: Default::default(),
        entries: vec![QuestEntry {
            quest: quests::quest_named("The Wolfrun Cart"),
            progress,
        }],
        completed: Default::default(),
        outcomes: Default::default(),
    });
    assert_eq!(
        player.log().entries,
        [QuestEntry {
            quest: quests::quest_named("The Wolfrun Cart"),
            progress: [1, 0, 0],
        }]
    );

    let mut player = walker_with(QuestLog {
        taught: Default::default(),
        entries: Vec::new(),
        completed: [
            quests::quest_named("The Wolfrun Cart"),
            quests::quest_named("Pelts for the Tanner"),
        ]
        .into(),
        outcomes: Default::default(),
    });
    player.beside(quests::npc_named("Tanner Hilda Brook"));
    let events = player.send(ZoneCommand::AcceptQuest {
        npc: quests::npc_named("Tanner Hilda Brook"),
        quest: quests::quest_named("The Missing Farmhand").get(),
    });
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Error { .. })),
        "{events:?}"
    );
    assert!(
        player
            .log()
            .entry(quests::quest_named("The Missing Farmhand"))
            .is_some()
    );
}

/// #1524's reachability audit, over the whole catalogue rather than one region: every quest's
/// prerequisite chain ends at a quest without one, and its giver, its ender and the creatures
/// its kill and collect objectives need are all placed in the hosted content.
#[test]
fn every_quest_is_reachable_with_its_people_and_creatures_placed() {
    let content = greyhaven_vale::content();
    let all = quests::quests();
    let by_id: std::collections::BTreeMap<_, _> =
        all.iter().map(|quest| (quest.id, quest)).collect();
    let mut problems = Vec::new();
    for quest in &all {
        let (mut at, mut steps) = (quest, 0);
        while let Some(previous) = at.prerequisite {
            steps += 1;
            match by_id.get(&previous) {
                Some(earlier) if steps <= all.len() => at = earlier,
                _ => {
                    problems.push(format!("{}: no chain to a first quest", quest.name));
                    break;
                }
            }
        }
        for npc in [quest.giver, quest.ender] {
            if content.npc(npc).is_none() {
                problems.push(format!("{}: {npc:?} is not placed", quest.name));
            }
        }
        for objective in &quest.objectives {
            let template = match *objective {
                QuestObjective::Kill { template, .. } => template,
                QuestObjective::Collect { item, source, .. } => {
                    if item_template(item).is_none() {
                        problems.push(format!("{}: {item:?} is no item", quest.name));
                    }
                    source
                }
                _ => continue,
            };
            if !content
                .creature_spawns()
                .iter()
                .any(|spawn| spawn.template == template)
            {
                problems.push(format!("{}: nothing to hunt ({template:?})", quest.name));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
