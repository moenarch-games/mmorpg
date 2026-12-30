//! The quest journeys' shared world: characters admitted at the Marshal with their turned-in
//! quests, and the server-checked commands a story is played with. Every [`World::stand_at`]
//! restores the zone from its canonical snapshot, and every character read checks that snapshot's
//! record against the live zone's (#1449).
use crate::support::{capture, classes, creature};

use std::collections::BTreeMap;
use std::sync::Arc;

use mmorpg_core::{
    CanonicalZoneSnapshot, CharacterId, CharacterLocation, CharacterRecord, CreatureId, EntityKind,
    ErrorCode, EvidenceId, ItemId, LoadSpotId, NpcId, PartyMember, PartyRoster, PartyState,
    QuestId, QuestLog, ZoneCommand, ZoneEvent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, quests};

pub const GREYHAVEN: ZoneId = ZoneId::new(1);
pub const WARDEN: u8 = 0;

pub struct World {
    pub zone: ZoneSimulation,
    pub sequences: BTreeMap<u32, u32>,
}

impl World {
    /// Wardens `(player, turned-in quests)` admitted at level 6 by the Marshal.
    pub fn new(characters: &[(u32, Vec<QuestId>)]) -> Self {
        let characters = characters
            .iter()
            .map(|(player, completed)| (*player, WARDEN, 6, completed.as_slice()));
        Self::admit(characters, |_, _| ())
    }

    /// Characters `(player, class, level, turned-in quests)`, each record changed by `edit`,
    /// admitted by the Marshal.
    pub fn admit<'a>(
        characters: impl IntoIterator<Item = (u32, u8, u8, &'a [QuestId])>,
        edit: impl Fn(u32, &mut CharacterRecord),
    ) -> Self {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(GREYHAVEN, Arc::clone(&content)).unwrap();
        let mut sequences = BTreeMap::new();
        for (player, class, level, completed) in characters {
            let mut donor = ZoneSimulation::with_content(GREYHAVEN, Arc::clone(&content)).unwrap();
            donor.add_player(player).unwrap();
            let mut donor = classes::at_level(donor, player, level);
            donor
                .apply_command(player, 1, ZoneCommand::ChooseClass { class, sex: 0 })
                .unwrap();
            donor.advance_tick().unwrap();
            let mut record = donor.capture_character(player, id(player)).unwrap();
            record.quests = QuestLog {
                completed: completed.iter().copied().collect(),
                ..QuestLog::default()
            };
            let [x, z] = content
                .npc(quests::npc_named("Marshal Elden Greywatch"))
                .unwrap()
                .position;
            record.location = CharacterLocation {
                zone_id: GREYHAVEN,
                position: [x + 100, 90, z + 100],
                facing: 0,
            };
            edit(player, &mut record);
            zone.admit_character(player, &record).unwrap();
            sequences.insert(player, 10);
        }
        zone.advance_tick().unwrap();
        Self { zone, sequences }
    }

    pub fn send(&mut self, player: u32, command: ZoneCommand) -> Vec<ZoneEvent> {
        let sequence = self.sequences.entry(player).or_default();
        *sequence += 1;
        self.zone.apply_command(player, *sequence, command).unwrap();
        self.zone.advance_tick().unwrap();
        self.zone.snapshot_for_player(player).unwrap().events
    }

    pub fn try_accept(&mut self, player: u32, npc: NpcId, quest: QuestId) -> Vec<ZoneEvent> {
        self.beside(player, npc);
        self.send(
            player,
            ZoneCommand::AcceptQuest {
                npc,
                quest: quest.get(),
            },
        )
    }

    pub fn accept(&mut self, player: u32, npc: NpcId, quest: QuestId) {
        let events = self.try_accept(player, npc, quest);
        assert_eq!(refusal(&events), None, "accepting {quest:?}: {events:?}");
    }

    pub fn turn_in(
        &mut self,
        player: u32,
        npc: NpcId,
        quest: QuestId,
        choice: u8,
    ) -> Vec<ZoneEvent> {
        self.beside(player, npc);
        self.send(
            player,
            ZoneCommand::CompleteQuest {
                npc,
                quest: quest.get(),
                choice,
            },
        )
    }

    /// Changes the canonical state and restores the zone from it, as recovery would.
    pub fn restore(&mut self, change: impl FnOnce(&mut CanonicalZoneSnapshot)) {
        let mut state = self.zone.snapshot().unwrap();
        change(&mut state);
        let content = Arc::clone(self.zone.content());
        self.zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    }

    /// Moves `player`'s body to have its feet at `[x, feet, z]` and advances a tick.
    pub fn place(&mut self, player: u32, [x, feet, z]: [i32; 3]) {
        self.restore(|state| {
            let record = state
                .players
                .iter_mut()
                .find(|record| record.player_id == player)
                .unwrap();
            record.position = [x as f32, (feet + 90) as f32, z as f32];
            record.velocity = [0.0; 3];
        });
        self.zone.advance_tick().unwrap();
    }

    /// Moves `player`'s body to stand (or float, under water) at `[x, z]` and advances a tick.
    pub fn stand_at(&mut self, player: u32, [x, z]: [i32; 2]) {
        let feet = self.zone.content().definition().ground_at(x, z);
        self.place(player, [x, feet, z]);
    }

    pub fn beside(&mut self, player: u32, npc: NpcId) {
        let [x, z] = self.zone.npc_placement(npc).unwrap().position;
        self.stand_at(player, [x + 100, z + 100]);
    }

    pub fn at_spot(&mut self, player: u32, at: [i32; 3]) {
        self.stand_at(player, [at[0], at[2]]);
    }

    pub fn act(&mut self, player: u32, npc: NpcId) -> Vec<ZoneEvent> {
        self.beside(player, npc);
        self.send(player, ZoneCommand::QuestAction { npc })
    }

    pub fn decide(&mut self, player: u32, npc: NpcId, option: u8) -> Vec<ZoneEvent> {
        self.beside(player, npc);
        self.send(player, ZoneCommand::Decide { npc, option })
    }

    pub fn inspect(&mut self, player: u32, spot: EvidenceId) -> Vec<ZoneEvent> {
        let at = self.zone.content().evidence_spot(spot).unwrap().at;
        self.at_spot(player, at);
        self.send(player, ZoneCommand::Inspect { spot: spot.get() })
    }

    pub fn lift(&mut self, player: u32, source: LoadSpotId) -> Vec<ZoneEvent> {
        let [x, _, z] = self.zone.content().load_spot(source).unwrap().at;
        self.stand_at(player, [x + 100, z + 100]);
        self.send(
            player,
            ZoneCommand::Lift {
                source: Some(source),
            },
        )
    }

    pub fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.zone.advance_tick().unwrap();
        }
    }

    pub fn character(&self, player: u32) -> CharacterRecord {
        capture::character(&self.zone, player, id(player))
    }

    pub fn log(&self, player: u32) -> QuestLog {
        self.character(player).quests
    }

    pub fn progress(&self, player: u32, quest: QuestId) -> Vec<u8> {
        let objectives = self.zone.content().quest(quest).unwrap().objectives.len();
        self.log(player).entry(quest).unwrap().progress[..objectives].to_vec()
    }

    pub fn copper(&self, player: u32) -> u32 {
        self.character(player).copper
    }

    pub fn carries(&self, player: u32, item: ItemId) -> u32 {
        self.character(player).inventory.count(item)
    }

    /// `foe`'s XZ feet.
    pub fn feet(&self, foe: CreatureId) -> [i32; 2] {
        let record = creature(&self.zone, foe);
        [
            record.position[0].round() as i32,
            record.position[2].round() as i32,
        ]
    }

    pub fn npc_seen(&self, player: u32, npc: NpcId) -> bool {
        self.zone
            .snapshot_for_player(player)
            .unwrap()
            .entities
            .iter()
            .any(|entity| entity.kind == EntityKind::Npc && entity.id == npc.get())
    }

    pub fn party(&mut self, members: &[u32]) {
        let state = PartyState {
            revision: 5,
            roster: Some(PartyRoster {
                party: 42,
                version: 1,
                members: members
                    .iter()
                    .map(|&player| PartyMember {
                        name: format!("Member {player}"),
                        player: Some(player),
                        online: true,
                    })
                    .collect(),
            }),
            invite: None,
        };
        for &player in members {
            assert!(self.zone.apply_party_state(player, state.clone()).unwrap());
        }
    }

    /// A reloaded character: saved, then admitted into a fresh zone at the same spot.
    pub fn reload(&mut self, player: u32) {
        let record = self.character(player);
        let mut zone =
            ZoneSimulation::with_content(GREYHAVEN, Arc::clone(self.zone.content())).unwrap();
        zone.admit_character(player, &record).unwrap();
        zone.advance_tick().unwrap();
        self.zone = zone;
    }
}

fn id(player: u32) -> CharacterId {
    CharacterId::new(format!("quester-{player}")).unwrap()
}

pub fn refusal(events: &[ZoneEvent]) -> Option<ErrorCode> {
    events.iter().find_map(|event| match event {
        ZoneEvent::Error { code, .. } => Some(*code),
        _ => None,
    })
}

/// Quests 1 to 32 (the opening, the region and the hamlets) turned in, and `extra`.
pub fn region_done(extra: &[u32]) -> Vec<QuestId> {
    (1..=32)
        .chain(extra.iter().copied())
        .map(QuestId::new)
        .collect()
}
