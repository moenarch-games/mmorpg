//! Fast, catalogue-driven quest transition tests (#1845), moved from core's unit tests (#1633).
//!
//! These fixtures seed durable character facts, not a second quest engine. The
//! real quest handlers still check NPC reach, prerequisites, progress and
//! rewards. No world tick, combat, or traversal is required to set up a case.
//! Gameplay journeys separately verify how the player earns these facts.

use std::{collections::BTreeMap, sync::Arc};

use mmorpg_core::{
    CharacterId, CharacterRecord, ClassChoice, DepthsRecord, EntityRef, ErrorCode, Inventory,
    MAX_PLAYER_LEVEL, MAX_QUEST_OBJECTIVES, NpcId, PlayerClass, Quest, QuestEntry, QuestLog,
    QuestObjective, QuestRequest, Sex, ZoneContent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;
use strum::VariantArray;

const PLAYER: u32 = 1;
const ZONE: ZoneId = ZoneId::new(1);

fn character_id() -> CharacterId {
    CharacterId::new("quest-transition").unwrap()
}

/// Only transitive requirements are completed; unrelated quests remain open.
/// Preserve the completed prerequisites' learned techniques and decision facts.
fn prerequisites(content: &ZoneContent, quest: &Quest, log: &mut QuestLog) {
    for id in quest.prerequisite.iter().chain(&quest.requires) {
        if log.completed.insert(*id) {
            let before = content.quest(*id).unwrap();
            prerequisites(content, before, log);
            log.taught.extend(before.techniques());
            if !before.decision.is_empty() {
                log.outcomes.insert(*id, 1);
            }
        }
    }
}

struct Harness {
    zone: ZoneSimulation,
    content: Arc<ZoneContent>,
    characters: BTreeMap<PlayerClass, CharacterRecord>,
}

impl Harness {
    fn new() -> Self {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(ZONE, Arc::clone(&content)).unwrap();
        let mut characters = BTreeMap::new();
        for &class in PlayerClass::VARIANTS {
            zone.create_character(
                PLAYER,
                ClassChoice {
                    class,
                    sex: Sex::Female,
                },
            )
            .unwrap();
            let record = zone.capture_character(PLAYER, character_id()).unwrap();
            characters.insert(class, record);
            assert!(zone.remove_player(PLAYER));
        }
        Self {
            zone,
            content,
            characters,
        }
    }

    /// One eligible class per ordinary quest, all eligible classes for class-bound supplies.
    fn fixtures(&self, quest: &Quest) -> Vec<CharacterRecord> {
        let mut log = QuestLog::default();
        prerequisites(&self.content, quest, &mut log);
        let all_classes = quest
            .supplies
            .iter()
            .any(|supply| !supply.classes.is_empty());
        let mut fixtures = Vec::new();
        for (&class, template) in &self.characters {
            let Some(level) = (1..=MAX_PLAYER_LEVEL).find(|&level| {
                quest.open_to(Some(class), level)
                    && log
                        .completed
                        .iter()
                        .all(|id| self.content.quest(*id).unwrap().open_to(Some(class), level))
            }) else {
                continue;
            };
            let mut record = template.clone();
            record.level = level;
            record.experience = 0;
            record.inventory = Inventory::default();
            record.quests = log.clone();
            record.depths = DepthsRecord::default();
            fixtures.push(record);
            if !all_classes {
                break;
            }
        }
        assert!(!fixtures.is_empty(), "{}: no eligible class", quest.name);
        fixtures
    }

    /// Admit a character beside the actual NPC, using a bounded set of nearby
    /// test positions. The authoritative reach/occlusion check chooses a usable
    /// one. This is placement for dialogue testing, not proof of navigability.
    fn beside(&mut self, record: &CharacterRecord, npc: NpcId, quest: &Quest) {
        let [x, z] = self.zone.npc_placement(npc).unwrap().position;
        for radius in [150, 300, 450] {
            for [dx, dz] in [[radius, 0], [-radius, 0], [0, radius], [0, -radius]] {
                if self.zone.player_is_alive(PLAYER).is_some() {
                    assert!(self.zone.remove_player(PLAYER));
                }
                let mut record = record.clone();
                let (x, z) = (x + dx, z + dz);
                let y = self.content.definition().ground_at(x, z)
                    + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1];
                record.location.zone_id = ZONE;
                record.location.position = [x, y, z];
                self.zone.admit_character(PLAYER, &record).unwrap();
                if self.zone.within_quest_reach(PLAYER, npc).unwrap() {
                    return;
                }
            }
        }
        panic!("{}: no dialogue position beside {npc:?}", quest.name);
    }

    fn record(&self) -> CharacterRecord {
        self.zone.capture_character(PLAYER, character_id()).unwrap()
    }

    fn request(&mut self, request: QuestRequest) -> Option<ErrorCode> {
        self.zone
            .quest_request(PLAYER, request)
            .unwrap()
            .map(|(code, _)| code)
    }

    fn accept(&mut self, quest: &Quest) -> Option<ErrorCode> {
        self.request(QuestRequest::Accept {
            npc: quest.giver,
            quest: quest.id.get(),
        })
    }

    fn complete(&mut self, quest: &Quest, choice: u8) -> Option<ErrorCode> {
        self.request(QuestRequest::Complete {
            npc: quest.ender,
            quest: quest.id.get(),
            choice,
        })
    }

    fn abandon(&mut self, quest: &Quest) -> Option<ErrorCode> {
        self.request(QuestRequest::Abandon {
            quest: quest.id.get(),
        })
    }
}

/// Seed the result of earlier gameplay, one objective at a time. Carried
/// progress belongs in the bag, and Thorn evidence in the durable record,
/// never in the log's stored progress array.
fn active(
    base: &CharacterRecord,
    quest: &Quest,
    decision: u8,
    fulfilled: impl Fn(usize, QuestObjective) -> u8,
) -> CharacterRecord {
    let mut record = base.clone();
    let mut progress = [0; MAX_QUEST_OBJECTIVES];
    for (index, &objective) in quest.objectives.iter().enumerate() {
        let count = fulfilled(index, objective);
        match objective {
            QuestObjective::DefeatThorn => {
                if count > 0 {
                    record.depths = DepthsRecord {
                        thorn_defeated: true,
                        receipt_run: 1,
                        credited: true,
                        drops: 0,
                    };
                }
            }
            QuestObjective::Decide { .. } => {
                progress[index] = if count > 0 { decision } else { 0 };
            }
            _ => {
                if let Some(item) = objective.carried_item() {
                    if count > 0 {
                        record.inventory.insert(item, u16::from(count)).unwrap();
                    }
                } else {
                    progress[index] = count;
                }
            }
        }
    }
    for supply in &quest.supplies {
        if supply.loaned() && supply.for_class(Some(record.class.class)) {
            record.inventory.insert(supply.item, 1).unwrap();
        }
    }
    record.quests.entries.push(QuestEntry {
        quest: quest.id,
        progress,
    });
    record
}

#[test]
fn every_quest_accepts_abandons_and_can_be_accepted_again() {
    let mut harness = Harness::new();
    let content = Arc::clone(&harness.content);
    for quest in content.quests() {
        for base in harness.fixtures(quest) {
            if !base.quests.completed.is_empty() {
                let mut locked = base.clone();
                locked.quests = QuestLog::default();
                harness.beside(&locked, quest.giver, quest);
                let before = harness.record();
                assert_eq!(
                    harness.accept(quest),
                    Some(ErrorCode::InvalidQuest),
                    "{}: locked",
                    quest.name
                );
                assert_eq!(harness.record(), before, "{}: locked refusal", quest.name);
            }

            harness.beside(&base, quest.giver, quest);
            assert_eq!(harness.accept(quest), None, "{}: accept", quest.name);
            let accepted = harness.record();
            assert!(accepted.quests.entry(quest.id).is_some(), "{}", quest.name);
            assert!(!accepted.quests.is_completed(quest.id), "{}", quest.name);
            for supply in &quest.supplies {
                let held = accepted.inventory.count(supply.item)
                    + u32::from(accepted.equipment.slots().contains(&Some(supply.item)));
                assert_eq!(
                    held,
                    u32::from(supply.for_class(Some(base.class.class))),
                    "{}: supply {:?}",
                    quest.name,
                    supply.item
                );
            }
            // Duplicate accept may be a harmless supply request (#1841), but
            // neither an extra item nor a new quest entry may appear.
            let _ = harness.accept(quest);
            assert_eq!(
                harness.record(),
                accepted,
                "{}: repeated accept",
                quest.name
            );
            assert_eq!(harness.abandon(quest), None, "{}: abandon", quest.name);
            let abandoned = harness.record();
            assert!(abandoned.quests.entry(quest.id).is_none(), "{}", quest.name);
            for supply in &quest.supplies {
                assert_eq!(abandoned.inventory.count(supply.item), 0, "{}", quest.name);
                assert!(
                    !abandoned.equipment.slots().contains(&Some(supply.item)),
                    "{}",
                    quest.name
                );
            }
            assert_eq!(harness.accept(quest), None, "{}: retake", quest.name);
            assert_eq!(harness.record(), accepted, "{}: retake", quest.name);
        }
    }
}

#[test]
fn every_quest_refuses_each_individually_missing_objective_and_loan() {
    let mut harness = Harness::new();
    let content = Arc::clone(&harness.content);
    for quest in content.quests() {
        for base in harness.fixtures(quest) {
            for missing in 0..quest.objectives.len() {
                let partial = active(&base, quest, 1, |index, objective| {
                    objective.required() - u8::from(index == missing)
                });
                harness.beside(&partial, quest.ender, quest);
                let before = harness.record();
                assert_eq!(
                    harness.complete(quest, 0),
                    Some(ErrorCode::QuestIncomplete),
                    "{}: missing objective {missing}",
                    quest.name
                );
                assert_eq!(
                    harness.record(),
                    before,
                    "{}: refused turn-in changed character",
                    quest.name
                );
            }
            for supply in &quest.supplies {
                if !supply.loaned() || !supply.for_class(Some(base.class.class)) {
                    continue;
                }
                let mut partial = active(&base, quest, 1, |_, objective| objective.required());
                partial.inventory.remove_item(supply.item, 1).unwrap();
                harness.beside(&partial, quest.ender, quest);
                let before = harness.record();
                assert_eq!(
                    harness.complete(quest, 0),
                    Some(ErrorCode::QuestIncomplete),
                    "{}: missing loan {:?}",
                    quest.name,
                    supply.item
                );
                assert_eq!(harness.record(), before, "{}", quest.name);
            }
        }
    }
}

#[test]
fn every_quest_can_turn_in_each_reward_and_decision_and_cannot_pay_twice() {
    let mut harness = Harness::new();
    let content = Arc::clone(&harness.content);
    for quest in content.quests() {
        for base in harness.fixtures(quest) {
            for decision in 1..=quest.decision.len().max(1) {
                for choice in 0..quest.rewards.choices.len().max(1) {
                    let ready = active(&base, quest, decision as u8, |_, objective| {
                        objective.required()
                    });
                    harness.beside(&ready, quest.ender, quest);
                    let before = harness.record();
                    assert_eq!(
                        harness.complete(quest, u8::MAX),
                        Some(ErrorCode::InvalidQuest),
                        "{}: invalid reward selection",
                        quest.name
                    );
                    assert_eq!(harness.record(), before, "{}", quest.name);
                    assert_eq!(
                        harness.complete(quest, choice as u8),
                        None,
                        "{}: decision {decision}, reward {choice}",
                        quest.name
                    );
                    let after = harness.record();
                    assert!(after.quests.entry(quest.id).is_none(), "{}", quest.name);
                    assert!(after.quests.is_completed(quest.id), "{}", quest.name);
                    let chosen = quest.decision.get(decision - 1);
                    assert_eq!(
                        after.quests.outcome(quest.id),
                        chosen.map(|_| decision as u8),
                        "{}: durable decision",
                        quest.name
                    );
                    assert_eq!(
                        after.copper,
                        before.copper + quest.rewards.copper + chosen.map_or(0, |o| o.reward),
                        "{}: copper reward",
                        quest.name
                    );
                    assert!(
                        quest
                            .techniques()
                            .all(|id| after.quests.taught.contains(&id))
                    );
                    let reward = quest.rewards.choices.get(choice).copied();
                    for &item in &quest.rewards.choices {
                        assert_eq!(
                            after.inventory.count(item),
                            u32::from(reward == Some(item)),
                            "{}: reward choice",
                            quest.name
                        );
                    }
                    for objective in &quest.objectives {
                        if let Some(item) = objective.carried_item() {
                            assert_eq!(
                                after.inventory.count(item),
                                u32::from(reward == Some(item)),
                                "{}: turn-in consumes its items",
                                quest.name
                            );
                        }
                    }
                    for supply in &quest.supplies {
                        assert_eq!(after.inventory.count(supply.item), 0, "{}", quest.name);
                    }
                    assert_eq!(
                        harness.complete(quest, choice as u8),
                        Some(ErrorCode::InvalidQuest),
                        "{}: duplicate turn-in",
                        quest.name
                    );
                    assert_eq!(harness.record(), after, "{}: paid twice", quest.name);
                }
            }
        }
    }
}

#[test]
fn every_use_item_objective_requires_the_item_and_can_advance_with_it() {
    let mut harness = Harness::new();
    let content = Arc::clone(&harness.content);
    for quest in content.quests() {
        for (index, objective) in quest.objectives.iter().enumerate() {
            let QuestObjective::UseItem { item, npc } = *objective else {
                continue;
            };
            let base = harness.fixtures(quest).remove(0);
            let missing = active(&base, quest, 1, |i, earlier| {
                if i < index { earlier.required() } else { 0 }
            });
            harness.beside(&missing, npc, quest);
            let before = harness.record();
            assert_eq!(
                harness.zone.quest_action(PLAYER, npc, None).unwrap(),
                Some((ErrorCode::MissingMaterials, Some(EntityRef::Npc(npc)))),
                "{}: no item",
                quest.name
            );
            assert_eq!(harness.record(), before, "{}", quest.name);

            let mut supplied = missing;
            supplied.inventory.insert(item, 1).unwrap();
            harness.beside(&supplied, npc, quest);
            assert_eq!(
                harness.zone.quest_action(PLAYER, npc, None).unwrap(),
                None,
                "{}: use item",
                quest.name
            );
            let after = harness.record();
            assert_eq!(after.inventory.count(item), 0, "{}", quest.name);
            let progress = after.quests.entry(quest.id).unwrap().progress;
            assert_eq!(progress[index], objective.required(), "{}", quest.name);
        }
    }
}

#[test]
fn every_talk_objective_advances_when_the_character_reaches_its_npc() {
    let mut harness = Harness::new();
    let content = Arc::clone(&harness.content);
    for quest in content.quests() {
        for (index, objective) in quest.objectives.iter().enumerate() {
            let QuestObjective::Talk { npc } = *objective else {
                continue;
            };
            let base = harness.fixtures(quest).remove(0);
            let before = active(&base, quest, 1, |i, earlier| {
                if i < index { earlier.required() } else { 0 }
            });
            harness.beside(&before, npc, quest);
            assert_eq!(
                harness.record().quests.entry(quest.id).unwrap().progress[index],
                0
            );
            harness.zone.advance_quest_objectives().unwrap();
            let after = harness.record();
            assert_eq!(
                after.quests.entry(quest.id).unwrap().progress[index],
                objective.required(),
                "{}: talk",
                quest.name
            );
        }
    }
}
