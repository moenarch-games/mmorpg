//! One Warden on one quest: a character with a saved quest log beside an NPC, and the commands
//! the single-player quest tests share.
use crate::support::{classes, restored};

use std::collections::BTreeSet;

use mmorpg_core::{
    CanonicalZoneSnapshot, CharacterId, CharacterLocation, MAX_QUEST_OBJECTIVES, NpcId, QuestId,
    QuestLog, ZoneCommand, ZoneEvent, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

use super::quest_world::{GREYHAVEN, WARDEN};

pub struct Player {
    pub zone: ZoneSimulation,
    pub sequence: u32,
}

impl Player {
    /// A Warden at `level` with the saved quest `log`, beside `npc`.
    pub fn saved(level: u8, log: QuestLog, npc: NpcId) -> Self {
        let content = greyhaven_vale::content();
        let mut donor = ZoneSimulation::with_content(GREYHAVEN, content.clone()).unwrap();
        donor.add_player(1).unwrap();
        let mut donor = classes::at_level(donor, 1, level);
        let class = ZoneCommand::ChooseClass {
            class: WARDEN,
            sex: 0,
        };
        donor.apply_command(1, 1, class).unwrap();
        donor.advance_tick().unwrap();
        let mut record = donor.capture_character(1, id()).unwrap();
        record.quests = log;
        let [x, z] = content.npc(npc).unwrap().position;
        record.location = CharacterLocation {
            zone_id: GREYHAVEN,
            position: [x + 100, content.definition().ground_at(x, z) + 90, z + 100],
            facing: 0,
        };
        let mut zone = ZoneSimulation::with_content(GREYHAVEN, content).unwrap();
        zone.admit_character(1, &record).unwrap();
        zone.advance_tick().unwrap();
        let mut player = Self { zone, sequence: 10 };
        player.beside(npc);
        player
    }

    pub fn send(&mut self, command: ZoneCommand) -> Vec<ZoneEvent> {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(1).unwrap().events
    }

    /// Edits the canonical state and restores it, as recovery would.
    pub fn restore(&mut self, edit: impl FnOnce(&mut CanonicalZoneSnapshot)) {
        self.zone = restored(&self.zone, edit);
    }

    /// Moves the player's body to stand at `[x, z]`, as walking there would.
    pub fn stand_at(&mut self, [x, z]: [i32; 2]) {
        let y = self.zone.content().definition().ground_at(x, z) + 90;
        self.restore(|state| {
            state.players[0].position = [x as f32, y as f32, z as f32];
            state.players[0].velocity = [0.; 3];
        });
        for _ in 0..3 {
            self.zone.advance_tick().unwrap();
        }
    }

    pub fn beside(&mut self, npc: NpcId) {
        let [x, z] = self.zone.npc_placement(npc).unwrap().position;
        self.stand_at([x + 150, z + 150]);
    }

    pub fn log(&self) -> QuestLog {
        self.zone.capture_character(1, id()).unwrap().quests
    }

    pub fn progress(&self, quest: QuestId) -> [u8; MAX_QUEST_OBJECTIVES] {
        self.log().entry(quest).unwrap().progress
    }
}

fn id() -> CharacterId {
    CharacterId::new("quester").unwrap()
}

/// A log with `quests` turned in and nothing open.
pub fn turned_in(quests: impl IntoIterator<Item = QuestId>) -> QuestLog {
    QuestLog {
        completed: quests.into_iter().collect(),
        ..QuestLog::default()
    }
}

/// `last` and every quest before it.
pub fn chain_to(last: QuestId) -> BTreeSet<QuestId> {
    let content = greyhaven_vale::content();
    std::iter::successors(Some(last), |&quest| {
        content.quest(quest).unwrap().prerequisite
    })
    .collect()
}
