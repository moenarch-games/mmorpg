//! The Core Vale's quest actions at NPCs (#1019, slice 2): a wounded watchman bandaged and
//! escorted home (35), the smith's trial arms lent and taken back (37), a distrustful resident
//! who hears an Arcanist only through a trusted party mate or a recommendation (40), a courier
//! who turns hostile when shown his pass (41) and a farmhand's medicine (42).
//!
//! Every action is a server-checked [`ZoneCommand::QuestAction`]; refusals change nothing,
//! each objective is credited once and stored in the log, so a canonical snapshot (every
//! `stand_at` here restores one) and a saved character carry it.
use super::quest_world::{WARDEN, World, refusal};
use crate::support::arena;

use mmorpg_core::{
    CreatureLife, EntityRef, ErrorCode, ItemId, NpcId, QuestEntry, QuestId, ZoneCommand, ZoneEvent,
};
use mmorpg_greyhaven::greyhaven_vale::{self, quests};

const ARCANIST: u8 = 2;
const CLERIC: u8 = 5;

/// Characters `(player, class, level, turned-in quests)` beside the Marshal.
fn admit(characters: &[(u32, u8, u8, &[QuestId])]) -> World {
    let mut world = World::admit(characters.iter().copied(), |_, _| ());
    for &(player, ..) in characters {
        world.beside(player, quests::npc_named("Marshal Elden Greywatch"));
    }
    world
}

impl World {
    /// A quest action from where `player` stands.
    fn act_here(&mut self, player: u32, npc: NpcId) -> Vec<ZoneEvent> {
        self.send(player, ZoneCommand::QuestAction { npc })
    }

    /// How many of `item` the bag and the worn slots hold.
    fn holds(&self, player: u32, item: ItemId) -> u32 {
        let record = self.character(player);
        record.inventory.count(item) + u32::from(record.equipment.slots().contains(&Some(item)))
    }
}

fn progressed(events: &[ZoneEvent], quest: QuestId, objective: u8) -> bool {
    events.iter().any(|event| {
        matches!(event, ZoneEvent::QuestProgress { quest: q, objective: o, .. }
            if *q == quest && *o == objective)
    })
}

/// The Wolfrun Trail down from Tam's terrace: the cutting, the landing, the ledge and the
/// west gate into the Outpost.
const TRAIL: [[i32; 2]; 6] = [
    [-5_400, 1_200],
    [-5_400, -1_800],
    [-4_200, -1_800],
    [-4_200, 2_135],
    [-3_400, 2_135],
    [-2_800, 2_135],
];

#[test]
fn a_wounded_watchman_is_bandaged_and_led_home_and_a_lost_escort_is_retried() {
    let quest = quests::quest_named("A Guard's Last Watch");
    let tam = quests::npc_named("Guardsman Tam Hollis");
    let mut world = admit(&[(
        1,
        WARDEN,
        4,
        &[
            quests::quest_named("The Wolfrun Cart"),
            quests::quest_named("Cut Sacks, Red Rags"),
        ],
    )]);
    world.accept(1, quests::npc_named("Marshal Elden Greywatch"), quest);
    // The Marshal hands over a bandage. A lost item is replaceable without
    // resetting the quest, but a second request never duplicates a held item.
    let bandage = quests::item_named("Clean Bandage");
    let giver = quests::npc_named("Marshal Elden Greywatch");
    assert_eq!(world.holds(1, bandage), 1);
    world.restore(|state| {
        state.players[0].inventory.remove_item(bandage, 1).unwrap();
    });
    let request = ZoneCommand::AcceptQuest {
        npc: giver,
        quest: quest.get(),
    };
    world.beside(1, tam);
    assert_eq!(
        refusal(&world.send(1, request)),
        Some(ErrorCode::OutOfRange)
    );
    assert_eq!(world.holds(1, bandage), 0);
    world.beside(1, giver);
    assert_eq!(refusal(&world.send(1, request)), None);
    assert_eq!(world.holds(1, bandage), 1);
    assert_eq!(refusal(&world.send(1, request)), None);
    assert_eq!(world.holds(1, bandage), 1);
    assert_eq!(world.progress(1, quest), [0, 0]);
    assert_eq!(
        refusal(&world.act_here(1, tam)),
        Some(ErrorCode::OutOfRange)
    );

    // At Tam the action bandages him first: the escort waits for that step.
    world.beside(1, tam);
    let events = world.act_here(1, tam);
    assert!(progressed(&events, quest, 0), "{events:?}");
    assert_eq!(world.holds(1, quests::item_named("Clean Bandage")), 0);
    assert_eq!(world.progress(1, quest), [1, 0]);
    assert!(world.zone.escort(tam).is_none());

    // A successfully used supply is no longer due even while the escort is open.
    world.beside(1, giver);
    assert_eq!(
        refusal(&world.send(1, request)),
        Some(ErrorCode::InvalidQuest)
    );
    assert_eq!(world.holds(1, bandage), 0);
    assert_eq!(world.progress(1, quest), [1, 0]);
    world.beside(1, tam);

    // Then he follows; running off fails the escort and he is back on his terrace.
    assert_eq!(refusal(&world.act_here(1, tam)), None);
    assert!(world.zone.escort(tam).is_some());
    world.stand_at(1, [0, 2_000]);
    let mut events = Vec::new();
    for _ in 0..=mmorpg_core::ESCORT_LEASH_TICKS {
        world.zone.advance_tick().unwrap();
        events.extend(world.zone.snapshot_for_player(1).unwrap().events);
    }
    assert_eq!(refusal(&events), Some(ErrorCode::EscortLost), "{events:?}");
    assert!(world.zone.escort(tam).is_none());
    let post = world.zone.content().npc(tam).unwrap().position;
    assert_eq!(world.zone.npc_placement(tam).unwrap().position, post);
    assert_eq!(world.progress(1, quest), [1, 0]);

    // Retried, he follows the player's trail down the climb and in through the west gate.
    world.beside(1, tam);
    assert_eq!(refusal(&world.act_here(1, tam)), None);
    let mut at = world.zone.npc_placement(tam).unwrap().position;
    let mut arrived = Vec::new();
    for corner in TRAIL {
        while at != corner {
            let (dx, dz) = (corner[0] - at[0], corner[1] - at[1]);
            let length = f64::from(dx).hypot(f64::from(dz));
            let step = length.min(300.0) / length;
            at = [
                at[0] + (f64::from(dx) * step).round() as i32,
                at[1] + (f64::from(dz) * step).round() as i32,
            ];
            world.stand_at(1, at);
            // Wait for him to limp up behind before going on.
            for _ in 0..mmorpg_core::golden::t30(150) {
                let him = world.zone.npc_placement(tam).unwrap().position;
                if f64::from(him[0] - at[0]).hypot(f64::from(him[1] - at[1])) <= 400.0 {
                    break;
                }
                world.zone.advance_tick().unwrap();
                arrived.extend(world.zone.snapshot_for_player(1).unwrap().events);
            }
        }
    }
    world.ticks(mmorpg_core::golden::t30(90) as u32);
    let escort = world.zone.escort(tam).cloned().expect("he rests inside");
    assert!(escort.rests_until > 0, "{escort:?}");
    assert_eq!(world.progress(1, quest), [1, 1], "{arrived:?}");
    let him = world.zone.npc_placement(tam).unwrap().position;
    assert_eq!(
        world
            .zone
            .content()
            .areas()
            .area_at(him[0], him[1])
            .map(|area| area.id()),
        Some(greyhaven_vale::vale::OUTPOST)
    );
    // Done is done: he needs nothing more, and the credit is stored progress.
    world.beside(1, tam);
    assert_eq!(
        refusal(&world.act_here(1, tam)),
        Some(ErrorCode::InvalidQuest)
    );
    assert_eq!(world.progress(1, quest), [1, 1]);

    let events = world.turn_in(1, quests::npc_named("Marshal Elden Greywatch"), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.log(1).is_completed(quest));
    // His rest over, he is back at his post for the next rescuer.
    world.ticks(mmorpg_core::ESCORT_REST_TICKS);
    assert!(world.zone.escort(tam).is_none());
    assert_eq!(world.zone.npc_placement(tam).unwrap().position, post);
}

#[test]
fn a_distrustful_resident_hears_an_arcanist_only_through_a_trusted_mate_or_a_recommendation() {
    let quest = quests::quest_named("A Quiet Introduction");
    let davin = quests::npc_named("Davin Moss");
    let before = [
        quests::quest_named("The Wolfrun Cart"),
        quests::quest_named("Cut Sacks, Red Rags"),
        quests::quest_named("The Bait Trail"),
    ];
    let recommended = [
        quests::quest_named("The Wolfrun Cart"),
        quests::quest_named("Cut Sacks, Red Rags"),
        quests::quest_named("The Bait Trail"),
        quests::quest_named("The Tanner's Ledger"),
    ];
    let mut world = admit(&[
        (1, ARCANIST, 4, &before),
        (2, WARDEN, 4, &before),
        (3, ARCANIST, 4, &recommended),
    ]);
    for player in [1, 2, 3] {
        world.accept(player, quests::npc_named("Marshal Elden Greywatch"), quest);
    }

    // Davin will not hear an Arcanist on their own: an actionable, authoritative refusal.
    world.beside(1, davin);
    let events = world.act_here(1, davin);
    assert!(
        events.contains(&ZoneEvent::Error {
            code: ErrorCode::Distrusted,
            target: Some(EntityRef::Npc(davin)),
        }),
        "{events:?}"
    );
    assert_eq!(world.progress(1, quest), [0]);

    // A party mate he trusts speaks for them only when beside him.
    world.party(&[1, 2]);
    assert_eq!(
        refusal(&world.act_here(1, davin)),
        Some(ErrorCode::Distrusted)
    );
    world.beside(2, davin);
    world.beside(1, davin);
    let events = world.act_here(1, davin);
    assert!(progressed(&events, quest, 0), "{events:?}");
    assert_eq!(world.progress(1, quest), [1]);
    // Sponsoring completes nothing for the sponsor; the Warden is heard on their own.
    assert_eq!(world.progress(2, quest), [0]);
    assert!(progressed(&world.act_here(2, davin), quest, 0));

    // An Arcanist Hilda vouches for (The Tanner's Ledger) needs no sponsor.
    world.beside(3, davin);
    assert!(progressed(&world.act_here(3, davin), quest, 0));

    // The interview is stored progress: a saved character keeps it, and the turn-in follows.
    for player in [1, 2, 3] {
        let events = world.turn_in(
            player,
            quests::npc_named("Marshal Elden Greywatch"),
            quest,
            0,
        );
        assert_eq!(refusal(&events), None, "{events:?}");
    }
}

#[test]
fn the_courier_turns_hostile_when_shown_his_pass_and_is_back_after_his_fall() {
    let quest = quests::quest_named("The Man at the Gate");
    let courier = quests::npc_named("Courier Wat Ferrow");
    let mut world = admit(&[(
        1,
        WARDEN,
        6,
        &[
            quests::quest_named("The Wolfrun Cart"),
            quests::quest_named("Cut Sacks, Red Rags"),
            quests::quest_named("The Bait Trail"),
            quests::quest_named("A Quiet Introduction"),
        ],
    )]);
    world.accept(1, quests::npc_named("Marshal Elden Greywatch"), quest);
    assert_eq!(world.holds(1, quests::item_named("Forged Toll Pass")), 1);
    assert!(!world.zone.npc_hidden(courier));

    // Questioning him is talking to him; then the pass is shown and he draws steel.
    world.beside(1, courier);
    assert_eq!(world.progress(1, quest), [1, 0, 0]);
    let events = world.act_here(1, courier);
    assert!(progressed(&events, quest, 1), "{events:?}");
    assert_eq!(world.holds(1, quests::item_named("Forged Toll Pass")), 0);
    assert!(world.zone.npc_hidden(courier));
    assert!(!world.npc_seen(1, courier));
    assert_eq!(
        refusal(&world.act_here(1, courier)),
        Some(ErrorCode::InvalidTarget)
    );
    let foe = crate::support::creature(&world.zone, quests::COURIER_FOE);
    assert_eq!(foe.life, CreatureLife::Alive);
    assert!(
        foe.threat
            .iter()
            .any(|entry| entry.entity == EntityRef::Player(1)),
        "he attacks the one who showed him the pass: {:?}",
        foe.threat
    );

    // A lost confrontation returns its NPC. The consumed pass must not strand the quest.
    world.beside(1, quests::npc_named("Marshal Elden Greywatch"));
    world.restore(|state| {
        let foe = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == quests::COURIER_FOE)
            .unwrap();
        foe.threat.clear();
        foe.ai = mmorpg_core::CreatureAi::Idle {
            timer: 0,
            destination: None,
        };
        foe.combat_timer = 0;
    });
    world.ticks(5);
    assert!(!world.zone.npc_hidden(courier));
    assert_eq!(world.progress(1, quest), [1, 1, 0]);
    world.beside(1, courier);
    assert_eq!(refusal(&world.act_here(1, courier)), None);
    assert!(world.zone.npc_hidden(courier));
    assert_eq!(world.holds(1, quests::item_named("Forged Toll Pass")), 0);
    assert_eq!(world.progress(1, quest), [1, 1, 0]);

    // Felled (a restored zone keeps the fight), he counts for the quest's kill.
    world.restore(|state| {
        let foe = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == quests::COURIER_FOE)
            .unwrap();
        foe.health = 1;
    });
    let target = EntityRef::Creature(quests::COURIER_FOE);
    world.send(1, ZoneCommand::SelectTarget(Some(target)));
    for _ in 0..mmorpg_core::golden::t30(300) {
        if world.progress(1, quest)[2] == 1 {
            break;
        }
        match arena::swing_at(&world.zone, 1, target) {
            Some(swing) => {
                world.send(1, swing);
            }
            None => world.ticks(1),
        }
    }
    assert_eq!(world.progress(1, quest), [1, 1, 1]);
    // The weapon is put away once the last stroke is over.
    world.send(1, arena::let_go());
    world.ticks(120);
    world.send(1, ZoneCommand::SetWeaponDrawn(false));
    let events = world.turn_in(1, quests::npc_named("Marshal Elden Greywatch"), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");

    // Once his body is gone he is back at the gate, his act resumed.
    world.ticks(mmorpg_core::unit::CORPSE_TICKS + 2);
    assert!(!world.zone.npc_hidden(courier));
    world.beside(1, courier);
    assert!(world.npc_seen(1, courier));
    assert_eq!(
        refusal(&world.act_here(1, courier)),
        Some(ErrorCode::InvalidQuest)
    );
    assert!(!world.zone.npc_hidden(courier));
}

#[test]
fn the_smiths_trial_counts_kills_with_the_loaned_weapon_and_takes_it_back() {
    let quest = quests::quest_named("The Smith's Trial");
    let chain = [
        quests::quest_named("The Wolfrun Cart"),
        QuestId::new(3),
        QuestId::new(4),
        QuestId::new(5),
        QuestId::new(6),
    ];
    let mut world = admit(&[
        (1, WARDEN, 5, &chain),
        (2, ARCANIST, 5, &chain),
        (3, CLERIC, 5, &chain),
    ]);
    // Each class borrows the trial arm it wields.
    for (player, loan) in [
        (1, quests::item_named("Wulfric's Trial Blade")),
        (2, quests::item_named("Wulfric's Trial Staff")),
        (3, quests::item_named("Wulfric's Trial Mace")),
    ] {
        world.accept(player, quests::npc_named("Marshal Elden Greywatch"), quest);
        assert_eq!(world.holds(player, loan), 1, "player {player}");
    }
    // Abandoning returns the loan.
    world.send(3, ZoneCommand::AbandonQuest { quest: quest.get() });
    assert_eq!(
        world.holds(3, quests::item_named("Wulfric's Trial Mace")),
        0
    );

    let bandits: Vec<_> = world
        .zone
        .content()
        .creature_spawns()
        .iter()
        .filter(|spawn| spawn.template == greyhaven_vale::units::templates::REDBRAND_BANDIT)
        .filter(|spawn| {
            world
                .zone
                .content()
                .areas()
                .area_at(spawn.position[0], spawn.position[1])
                .is_some_and(|area| area.id() == greyhaven_vale::vale::REDBRAND_HOLLOW)
        })
        .map(|spawn| (spawn.id, spawn.position))
        .take(3)
        .collect();
    assert_eq!(bandits.len(), 3);
    let fell = |world: &mut World, (bandit, [x, z]): (mmorpg_core::CreatureId, [i32; 2])| {
        world.stand_at(1, [x + 80, z]);
        world.restore(|state| {
            let creature = state
                .creatures
                .iter_mut()
                .find(|creature| creature.creature_id == bandit)
                .unwrap();
            creature.health = 1;
        });
        let target = EntityRef::Creature(bandit);
        world.send(1, ZoneCommand::SelectTarget(Some(target)));
        for _ in 0..mmorpg_core::golden::t30(300) {
            let dead = world
                .zone
                .snapshot()
                .unwrap()
                .creatures
                .iter()
                .any(|c| c.creature_id == bandit && c.life != CreatureLife::Alive);
            if dead {
                break;
            }
            match arena::swing_at(&world.zone, 1, target) {
                Some(swing) => {
                    world.send(1, swing);
                }
                None => world.ticks(1),
            }
        }
        world.send(1, arena::let_go());
        world.send(1, ZoneCommand::SetWeaponDrawn(false));
    };

    // A kill with the warden's own blade proves nothing about the smith's.
    fell(&mut world, bandits[0]);
    assert_eq!(world.progress(1, quest), [0, 0]);
    // With the trial blade in hand, each kill counts.
    let slot = world
        .character(1)
        .inventory
        .slots()
        .iter()
        .position(|stack| {
            stack.is_some_and(|stack| stack.item() == quests::item_named("Wulfric's Trial Blade"))
        })
        .unwrap();
    world.send(
        1,
        ZoneCommand::EquipItem {
            bag_slot: u8::try_from(slot).unwrap(),
        },
    );
    fell(&mut world, bandits[1]);
    fell(&mut world, bandits[2]);
    assert_eq!(world.progress(1, quest), [2, 0]);
    world.beside(1, quests::npc_named("Smith Wulfric Hale"));
    assert_eq!(world.progress(1, quest), [2, 1]);

    // The loan comes back at the turn-in, straight from the hand that holds it.
    let events = world.turn_in(1, quests::npc_named("Marshal Elden Greywatch"), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(
        world.holds(1, quests::item_named("Wulfric's Trial Blade")),
        0
    );

    // Without the loan there is no turn-in, whatever else is done.
    world.restore(|state| {
        let record = state
            .players
            .iter_mut()
            .find(|record| record.player_id == 2)
            .unwrap();
        record.inventory = mmorpg_core::Inventory::default();
        let entry = record
            .quests
            .entries
            .iter_mut()
            .find(|entry| entry.quest == quest)
            .unwrap();
        entry.progress = [2, 1, 0];
    });
    let events = world.turn_in(2, quests::npc_named("Marshal Elden Greywatch"), quest, 0);
    assert_eq!(refusal(&events), Some(ErrorCode::QuestIncomplete));
    // Losing the loan after doing the work is recoverable at the original giver.
    let giver = quests::npc_named("Marshal Elden Greywatch");
    world.accept(2, giver, quest);
    assert_eq!(world.progress(2, quest), [2, 1]);
    assert_eq!(
        world.holds(2, quests::item_named("Wulfric's Trial Staff")),
        1
    );
    assert_eq!(
        world.holds(2, quests::item_named("Wulfric's Trial Blade")),
        0
    );
    assert_eq!(refusal(&world.turn_in(2, giver, quest, 0)), None);
    assert!(world.log(2).is_completed(quest));
    assert_eq!(
        world.holds(2, quests::item_named("Wulfric's Trial Staff")),
        0
    );
}

#[test]
fn the_millers_medicine_goes_to_the_mill_and_then_to_jory() {
    let quest = quests::quest_named("The Miller's Medicine");
    let mut world = admit(&[(
        1,
        WARDEN,
        3,
        &[
            quests::quest_named("The Wolfrun Cart"),
            QuestId::new(3),
            QuestId::new(4),
            QuestId::new(29),
        ],
    )]);
    world.accept(1, quests::npc_named("Herbalist Nessa"), quest);
    assert_eq!(world.holds(1, quests::item_named("Fever Draught")), 1);

    // Jory gets it only once the mill has the word: the action keeps the quest's order.
    world.beside(1, quests::npc_named("Farmhand Jory"));
    assert_eq!(world.progress(1, quest), [0, 0]);
    assert_eq!(
        refusal(&world.act_here(1, quests::npc_named("Farmhand Jory"))),
        Some(ErrorCode::InvalidQuest)
    );
    assert_eq!(world.holds(1, quests::item_named("Fever Draught")), 1);
    world.beside(1, quests::npc_named("Miller Hanne"));
    assert_eq!(world.progress(1, quest), [1, 0]);
    world.beside(1, quests::npc_named("Farmhand Jory"));
    let events = world.act_here(1, quests::npc_named("Farmhand Jory"));
    assert!(progressed(&events, quest, 1), "{events:?}");
    assert_eq!(world.holds(1, quests::item_named("Fever Draught")), 0);
    let events = world.turn_in(1, quests::npc_named("Miller Hanne"), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.log(1).is_completed(quest));
    assert_eq!(
        world.log(1).entries,
        Vec::<QuestEntry>::new(),
        "nothing else open"
    );
}
