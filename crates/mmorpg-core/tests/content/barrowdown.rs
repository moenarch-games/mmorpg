//! Barrowdown's ring and barrow (#1019, slice 5a): Old Maud's warning about her stones (63), the
//! ring's measure worked in its inscription's order (64), the grave robber talked round or fought
//! for the barrow's torc (65), and Maud's distrust of a staff shown in hand, overcome by putting
//! it away, a trusted party mate or Gwen's word (66).
//!
//! Every step is a server-checked command; refusals change nothing, each objective is credited
//! once, and every `stand_at` restores the zone from its canonical snapshot, so recovery carries
//! the order worked so far, the decision and the fight.
use super::quest_world::{WARDEN, World, refusal};
use crate::support::{arena, creature};

use mmorpg_core::{
    CreatureLife, EntityRef, Equipment, EquipmentSlot, ErrorCode, EvidenceId, ItemId, MechanismId,
    NpcId, QuestId, ZoneCommand, ZoneEvent,
};
use mmorpg_greyhaven::greyhaven_vale::{self, barrowdown, quests};

const ARCANIST: u8 = 2;
fn gwen_npc() -> NpcId {
    quests::npc_named("Alewife Gwen Barrow")
}
fn maud_npc() -> NpcId {
    quests::npc_named("Old Maud")
}
const COBB: NpcId = barrowdown::COBB;
/// The Apprentice Wand, a staff-family main-hand weapon.
const WAND: ItemId = ItemId::new(4);

/// The quests before *Maud's Warning*: the opening and the region's 1-14 and 16, and `extra`.
/// *Grain for the Barrow Rest* (15) is left out unless asked for: it is Gwen's word for Maud.
fn before(extra: &[u32]) -> Vec<QuestId> {
    (1..=14)
        .chain([16])
        .chain(extra.iter().copied())
        .map(QuestId::new)
        .collect()
}

/// Characters `(player, class, staff in hand)`, each having turned in `completed`, admitted at
/// level 6 by the Marshal.
fn admit(players: &[(u32, u8, bool)], completed: &[QuestId]) -> World {
    let staff = |player| players.iter().any(|&(id, _, staff)| id == player && staff);
    World::admit(
        players
            .iter()
            .map(|&(player, class, _)| (player, class, 6, completed)),
        |player, record| {
            let mut slots = *record.equipment.slots();
            slots[usize::from(EquipmentSlot::MainHand.index())] = staff(player).then_some(WAND);
            record.equipment = Equipment::from_slots(slots).unwrap();
        },
    )
}

impl World {
    /// Works a ring stone from beside it, on the ring's side.
    fn work(&mut self, player: u32, stone: MechanismId) -> Vec<ZoneEvent> {
        let [x, _, z] = self.zone.content().mechanism(stone).unwrap().at;
        let (dx, dz) = (47_000 - x, 60_000 - z);
        self.stand_at(player, [x + dx.signum() * 120, z + dz.signum() * 120]);
        self.send(
            player,
            ZoneCommand::Operate {
                mechanism: stone.get(),
            },
        )
    }

    fn foe_life(&self) -> Option<CreatureLife> {
        self.zone
            .snapshot()
            .unwrap()
            .creatures
            .into_iter()
            .find(|creature| creature.creature_id == barrowdown::GRAVE_ROBBER_FOE)
            .map(|creature| creature.life)
    }
}

#[test]
fn the_ring_spots_and_stones_stand_on_their_ground_and_cobb_digs_west_of_it() {
    let content = greyhaven_vale::content();
    let ground = |at: [i32; 3]| content.definition().ground_at(at[0], at[2]);
    for spot in 21..=24 {
        let spot = content.evidence_spot(EvidenceId::new(spot)).unwrap();
        assert!((spot.at[1] - ground(spot.at)).abs() <= 50, "{}", spot.name);
    }
    let measure = content.sequence(barrowdown::RING_MEASURE).unwrap();
    assert_eq!(measure.mechanisms.len(), 4);
    for stone in &measure.mechanisms {
        let stone = content.mechanism(*stone).unwrap();
        assert_eq!(stone.at[1], ground(stone.at), "{}", stone.name);
    }
    // Old Maud gives and takes the ring's quests; Cobb is no quest giver and keeps no routine.
    assert_eq!(
        content.npc(maud_npc()).unwrap().role,
        mmorpg_core::NpcRole::QuestGiver
    );
    assert!(content.routine(COBB).is_none());
    assert_eq!(
        mmorpg_greyhaven::item_value(quests::item_named("Barrow Torc")).map(|value| value.category),
        Some(mmorpg_core::ItemCategory::Quest)
    );
}

#[test]
fn mauds_warning_hears_her_out_and_reads_the_two_stones() {
    let quest = quests::quest_named("Maud's Warning");
    let mut world = admit(&[(1, WARDEN, false)], &before(&[]));
    world.accept(1, gwen_npc(), quest);
    // Standing beside Maud is hearing her account.
    world.beside(1, maud_npc());
    assert_eq!(world.progress(1, quest), [1, 0, 0]);
    for spot in [
        quests::spot_named("spade marks at the north-east stone"),
        quests::spot_named("an offering scattered at the south-west stone"),
    ] {
        let events = world.inspect(1, spot);
        assert_eq!(refusal(&events), None, "{events:?}");
    }
    assert_eq!(world.progress(1, quest), [1, 1, 1]);
    // Read once: a second look credits nothing twice.
    world.inspect(1, quests::spot_named("spade marks at the north-east stone"));
    assert_eq!(world.progress(1, quest), [1, 1, 1]);
    let events = world.turn_in(1, maud_npc(), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.log(1).is_completed(quest));
}

#[test]
fn the_rings_measure_is_worked_in_the_inscriptions_order_and_a_wrong_stone_starts_it_over() {
    use barrowdown::{DAWN_STONE, DUSK_STONE, NIGHT_STONE, NOON_STONE};
    let quest = quests::quest_named("The Ring's Measure");
    let mut world = admit(&[(1, WARDEN, false), (2, WARDEN, false)], &before(&[63]));
    world.accept(1, maud_npc(), quest);
    // Before the lintel is read the stones answer nothing.
    world.work(1, DAWN_STONE);
    assert_eq!(world.progress(1, quest), [0, 0]);
    // A character without the quest works the stones to no effect on anyone.
    let events = world.work(2, DAWN_STONE);
    assert_eq!(refusal(&events), None);
    assert!(world.log(2).entry(quest).is_none());
    world.inspect(1, quests::spot_named("the lintel's inscription"));
    assert_eq!(world.progress(1, quest), [1, 0]);
    // Dawn, then noon: two in order, and dawn's again is no harm once counted.
    for stone in [DAWN_STONE, NOON_STONE] {
        let events = world.work(1, stone);
        assert_eq!(refusal(&events), None, "{events:?}");
    }
    assert_eq!(world.progress(1, quest), [1, 2]);
    let events = world.work(1, NOON_STONE);
    assert_eq!(refusal(&events), None);
    assert_eq!(world.progress(1, quest), [1, 2]);
    // The night stone out of turn: the ring forgets, and the player is told.
    let events = world.work(1, NIGHT_STONE);
    assert_eq!(refusal(&events), Some(ErrorCode::OutOfOrder));
    assert_eq!(world.progress(1, quest), [1, 0]);
    // The order kept so far survives a reload; a wrong first stone starts over at the first.
    world.work(1, DAWN_STONE);
    world.reload(1);
    assert_eq!(world.progress(1, quest), [1, 1]);
    let events = world.work(1, DAWN_STONE);
    assert_eq!(refusal(&events), None);
    assert_eq!(world.progress(1, quest), [1, 1]);
    world.work(1, NIGHT_STONE);
    assert_eq!(world.progress(1, quest), [1, 0]);
    for stone in [DAWN_STONE, NOON_STONE, DUSK_STONE, NIGHT_STONE] {
        let events = world.work(1, stone);
        assert_eq!(refusal(&events), None, "{stone:?}: {events:?}");
    }
    assert_eq!(world.progress(1, quest), [1, 4]);
    // Done is done: further stones change nothing.
    let events = world.work(1, NOON_STONE);
    assert_eq!(refusal(&events), None);
    assert_eq!(world.progress(1, quest), [1, 4]);
    let events = world.turn_in(1, maud_npc(), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
}

/// A character on *The Grave Robber* with the turned earth followed to Cobb.
fn robber(players: &[(u32, u8, bool)]) -> World {
    let mut world = admit(players, &before(&[63, 64]));
    for &(player, ..) in players {
        world.accept(player, maud_npc(), quests::quest_named("The Grave Robber"));
        let events = world.inspect(player, quests::spot_named("turned earth west of the ring"));
        assert_eq!(refusal(&events), None, "{events:?}");
    }
    world
}

#[test]
fn the_grave_robber_hands_the_torc_over_when_talked_round() {
    let quest = quests::quest_named("The Grave Robber");
    let mut world = robber(&[(1, WARDEN, false)]);
    assert_eq!(world.progress(1, quest), [1, 0, 0]);
    let events = world.decide(1, COBB, 1);
    assert_eq!(refusal(&events), None, "{events:?}");
    // The choice is stored and the torc is in the bag; Cobb stays at his diggings.
    assert_eq!(world.progress(1, quest), [1, 1, 0]);
    assert_eq!(world.carries(1, quests::item_named("Barrow Torc")), 1);
    assert!(!world.zone.npc_hidden(COBB));
    assert!(matches!(
        world.foe_life(),
        Some(CreatureLife::Despawned { .. })
    ));
    // Deciding again changes nothing; with the torc in the bag there is nothing to carry out.
    assert_eq!(
        refusal(&world.decide(1, COBB, 2)),
        Some(ErrorCode::InvalidQuest)
    );
    assert_eq!(refusal(&world.act(1, COBB)), Some(ErrorCode::InvalidQuest));
    // Turned in, the torc goes home and the peaceful choice stays with the character.
    let events = world.turn_in(1, maud_npc(), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.carries(1, quests::item_named("Barrow Torc")), 0);
    assert_eq!(world.log(1).outcome(quest), Some(1));
    world.reload(1);
    assert_eq!(world.log(1).outcome(quest), Some(1));
}

#[test]
fn the_grave_robber_fights_when_faced_and_the_torc_comes_from_his_body() {
    let quest = quests::quest_named("The Grave Robber");
    let mut world = robber(&[(1, WARDEN, false)]);
    let events = world.decide(1, COBB, 2);
    assert_eq!(refusal(&events), None, "{events:?}");
    // He turns: the NPC is gone while his foe stands and attacks the one who chose the fight.
    assert_eq!(world.progress(1, quest), [1, 2, 0]);
    assert_eq!(world.carries(1, quests::item_named("Barrow Torc")), 0);
    assert!(world.zone.npc_hidden(COBB));
    let foe = creature(&world.zone, barrowdown::GRAVE_ROBBER_FOE);
    assert_eq!(foe.life, CreatureLife::Alive);
    assert!(
        foe.threat
            .iter()
            .any(|entry| entry.entity == EntityRef::Player(1)),
        "{:?}",
        foe.threat
    );
    // Felled (a restored zone keeps the fight), his body yields the torc.
    world.restore(|state| {
        let foe = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == barrowdown::GRAVE_ROBBER_FOE)
            .unwrap();
        foe.health = 1;
    });
    let target = EntityRef::Creature(barrowdown::GRAVE_ROBBER_FOE);
    world.send(1, ZoneCommand::SelectTarget(Some(target)));
    for _ in 0..mmorpg_core::golden::t30(600) {
        if world.carries(1, quests::item_named("Barrow Torc")) == 1 {
            break;
        }
        let view = world.zone.snapshot_for_player(1).unwrap();
        if let Some(loot) = view.loot {
            world.send(1, ZoneCommand::Loot(loot.claim));
            continue;
        }
        match arena::swing_at(&world.zone, 1, target) {
            Some(swing) => {
                world.send(1, swing);
            }
            None => world.zone.advance_tick().unwrap(),
        }
    }
    assert_eq!(world.carries(1, quests::item_named("Barrow Torc")), 1);
    assert_eq!(world.progress(1, quest)[..2], [1, 2]);
    world.send(1, ZoneCommand::SetWeaponDrawn(false));
    let events = world.turn_in(1, maud_npc(), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.log(1).outcome(quest), Some(2));
}

#[test]
fn a_robber_who_gives_up_his_fight_is_faced_again_at_his_diggings() {
    let quest = quests::quest_named("The Grave Robber");
    let mut world = robber(&[(1, WARDEN, false)]);
    world.decide(1, COBB, 2);
    assert!(world.zone.npc_hidden(COBB));
    // The player runs back to Maud and the fight drops off (his threat cleared): he leaves the
    // world and Cobb is back, the choice still stored.
    world.beside(1, maud_npc());
    world.restore(|state| {
        let foe = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == barrowdown::GRAVE_ROBBER_FOE)
            .unwrap();
        foe.threat.clear();
        foe.ai = mmorpg_core::CreatureAi::Idle {
            timer: 0,
            destination: None,
        };
        foe.combat_timer = 0;
    });
    for _ in 0..5 {
        world.zone.advance_tick().unwrap();
    }
    assert!(!world.zone.npc_hidden(COBB));
    assert_eq!(world.progress(1, quest), [1, 2, 0]);
    // A quest action at Cobb faces him again: the choice stands and he fights.
    let events = world.act(1, COBB);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.zone.npc_hidden(COBB));
    assert_eq!(world.foe_life(), Some(CreatureLife::Alive));
    assert_eq!(world.progress(1, quest), [1, 2, 0]);
}

/// A character on *A Matter of Belief* by Maud: `(player, class, staff in hand)`, with `extra`
/// turned in.
fn believer(players: &[(u32, u8, bool)], extra: &[u32]) -> World {
    let mut done = vec![63, 64, 65];
    done.extend_from_slice(extra);
    let mut world = admit(players, &before(&done));
    for &(player, ..) in players {
        world.accept(
            player,
            gwen_npc(),
            quests::quest_named("A Matter of Belief"),
        );
    }
    world
}

#[test]
fn maud_refuses_a_shown_staff_with_its_reason_and_hears_its_bearer_once_it_is_put_away() {
    let quest = quests::quest_named("A Matter of Belief");
    // Not a class rule: an Arcanist with the wand in hand and a Warden holding one alike.
    let mut world = believer(&[(1, ARCANIST, true), (2, WARDEN, true)], &[]);
    for player in [1, 2] {
        let events = world.act(player, maud_npc());
        assert_eq!(refusal(&events), Some(ErrorCode::StaffShown), "{events:?}");
        assert_eq!(world.progress(player, quest), [0]);
    }
    // Put away into the bag, the staff no longer stands between them.
    world.send(
        1,
        ZoneCommand::UnequipItem {
            equipment_slot: EquipmentSlot::MainHand.index(),
        },
    );
    assert_eq!(world.carries(1, WAND), 1);
    let events = world.act(1, maud_npc());
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.progress(1, quest), [1]);
    let events = world.turn_in(1, maud_npc(), quest, 0);
    assert_eq!(refusal(&events), None, "{events:?}");
}

#[test]
fn a_trusted_party_mate_or_gwens_word_has_maud_hear_a_staff_bearer() {
    let quest = quests::quest_named("A Matter of Belief");
    // A party mate without a staff speaks for the Arcanist; it completes nothing for the mate.
    let mut world = believer(&[(1, ARCANIST, true), (2, WARDEN, false)], &[]);
    world.party(&[1, 2]);
    world.beside(2, maud_npc());
    let events = world.act(1, maud_npc());
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.progress(1, quest), [1]);
    assert_eq!(world.progress(2, quest), [0]);
    // A mate showing a staff too speaks for nobody.
    let mut world = believer(&[(1, ARCANIST, true), (2, WARDEN, true)], &[]);
    world.party(&[1, 2]);
    world.beside(2, maud_npc());
    assert_eq!(
        refusal(&world.act(1, maud_npc())),
        Some(ErrorCode::StaffShown)
    );
    // Alone, Gwen's word (her grain brought back, quest 15) is enough.
    let mut world = believer(&[(1, ARCANIST, true)], &[15]);
    let events = world.act(1, maud_npc());
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.progress(1, quest), [1]);
}
