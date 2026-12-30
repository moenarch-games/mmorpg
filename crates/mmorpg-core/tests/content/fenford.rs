//! The village and the river (#1019, slice 6a): Ferryman Osk's rope block found on the ford's
//! bed (71), the ford's three stakes surveyed for him (72), Miller Wynne's brake wheel carried
//! from the cart and fitted (74), spring water carried from the alders to Hob Ferris (75), and the
//! smuggler's token handed to the Watch or left for Osk, with different rewards (77).
//!
//! Every step is a server-checked command; refusals change nothing, each objective is credited
//! once, and every `stand_at` restores the zone from its canonical snapshot, so recovery carries
//! the loads, the wheel and the decision.
use super::quest_world::{World, refusal, region_done};

use mmorpg_core::{ErrorCode, LoadKind, NpcId, QuestId, ZoneCommand};
use mmorpg_greyhaven::greyhaven_vale::{self, fenford, quests};

const HOB: NpcId = NpcId::new(27);
fn wynne_npc() -> NpcId {
    quests::npc_named("Miller Wynne")
}
fn osk_npc() -> NpcId {
    quests::npc_named("Ferryman Osk")
}
const CORWIN: NpcId = fenford::WATCHMAN_CORWIN;
const TEAGUE: NpcId = fenford::BOATMAN_TEAGUE;
fn rope_quest() -> QuestId {
    quests::quest_named("The Ferryman's Rope")
}
fn reckoning_quest() -> QuestId {
    quests::quest_named("The Ford's Reckoning")
}
fn mill_wheel_quest() -> QuestId {
    quests::quest_named("The Missing Mill Wheel")
}
fn water_quest() -> QuestId {
    quests::quest_named("Water for the Rest")
}
fn token_quest() -> QuestId {
    quests::quest_named("The Smuggler's Token")
}

#[test]
fn fenfords_spots_stand_on_their_ground_and_its_people_at_their_posts() {
    let content = greyhaven_vale::content();
    let ground = |at: [i32; 3]| content.definition().ground_at(at[0], at[2]);
    let spots = [
        quests::spot_named("the frayed rope at Osk's post"),
        quests::spot_named("the ford's bed"),
        quests::spot_named("the ford's north stake"),
        quests::spot_named("the ford's middle stake"),
        quests::spot_named("the ford's south stake"),
        quests::spot_named("the alder roots"),
    ];
    for spot in spots {
        let spot = content.evidence_spot(spot).unwrap();
        assert!(
            (spot.at[1] - ground(spot.at)).abs() <= 50,
            "{} at {:?}: ground {}",
            spot.name,
            spot.at,
            ground(spot.at)
        );
    }
    // The block lies under wading water on the ford's bed; the middle stake stands in it.
    for spot in [
        quests::spot_named("the ford's bed"),
        quests::spot_named("the ford's middle stake"),
    ] {
        let at = content.evidence_spot(spot).unwrap().at;
        let water = content
            .waters()
            .iter()
            .find(|water| water.contains(at[0], at[2]))
            .expect("in the river");
        let depth = water.surface - at[1];
        // Feet swim from 1.3 m down (`water::SWIM_DEPTH_UNITS`).
        assert!((1..130).contains(&depth), "{depth}");
    }
    for source in [fenford::CRATED_WHEEL, fenford::SPRING_JUG] {
        let spot = content.load_spot(source).unwrap();
        assert!(
            (spot.at[1] - ground(spot.at)).abs() <= 50,
            "{} at {:?}: ground {}",
            spot.name,
            spot.at,
            ground(spot.at)
        );
    }
    assert_eq!(
        content.load_spot(fenford::SPRING_JUG).unwrap().kind,
        LoadKind::WaterJug
    );
    // The spring is in the Fenwater Alders, some 95 m up the bank from the inn.
    let spring = content.load_spot(fenford::SPRING_JUG).unwrap().at;
    assert_eq!(
        greyhaven_vale::design::forest_at(spring[0], spring[2]).map(|forest| forest.name.as_str()),
        Some("Fenwater Alders")
    );
    let inn = content.npc(HOB).unwrap().position;
    let carry = f64::from(spring[0] - inn[0]).hypot(f64::from(spring[2] - inn[1]));
    assert!(carry > 9_000.0, "{carry}");
    // The block and the shipment are hidden, with their directions.
    for spot in [
        quests::spot_named("the ford's bed"),
        quests::spot_named("the alder roots"),
    ] {
        assert!(content.evidence_spot(spot).unwrap().hidden());
    }
    for npc in [CORWIN, TEAGUE] {
        let position = content.npc(npc).unwrap().position;
        assert_eq!(
            content
                .areas()
                .area_at(position[0], position[1])
                .map(|area| area.id()),
            Some(greyhaven_vale::wilds::FENWATER_CROSSING)
        );
    }
    for item in [
        quests::item_named("Rope Block"),
        quests::item_named("Smuggler's Token"),
    ] {
        assert_eq!(
            mmorpg_greyhaven::item_value(item).map(|value| value.category),
            Some(mmorpg_core::ItemCategory::Quest)
        );
    }
    // The regional story has IDs 1–86 through Westmere. The Warden lessons use 101–105.
    let ids: Vec<u32> = content
        .quests()
        .iter()
        .map(|quest| quest.id.get())
        .collect();
    assert_eq!(ids, (1..=86).chain(101..=105).collect::<Vec<_>>());
}

#[test]
fn osks_rope_block_is_found_on_the_fords_bed_from_his_directions() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    let bed = world
        .zone
        .content()
        .evidence_spot(quests::spot_named("the ford's bed"))
        .unwrap()
        .clone();
    // Before the quest, the bed hides nothing.
    assert_eq!(
        refusal(&world.inspect(1, quests::spot_named("the ford's bed"))),
        Some(ErrorCode::InvalidQuest)
    );
    world.accept(1, osk_npc(), rope_quest());
    let events = world.inspect(1, quests::spot_named("the frayed rope at Osk's post"));
    assert_eq!(refusal(&events), None, "{events:?}");
    // A step too far from the block finds nothing.
    world.stand_at(1, [bed.at[0] + bed.reach + 100, bed.at[2]]);
    let events = world.send(
        1,
        ZoneCommand::Inspect {
            spot: quests::spot_named("the ford's bed").get(),
        },
    );
    assert_eq!(refusal(&events), Some(ErrorCode::OutOfRange));
    // Wading on the ford's bed, the player finds it, once.
    let events = world.inspect(1, quests::spot_named("the ford's bed"));
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.carries(1, quests::item_named("Rope Block")), 1);
    let events = world.send(
        1,
        ZoneCommand::Inspect {
            spot: quests::spot_named("the ford's bed").get(),
        },
    );
    assert_eq!(refusal(&events), Some(ErrorCode::InvalidQuest));
    assert_eq!(
        world.progress(1, rope_quest()),
        [1, 0],
        "the log stores nothing for the find: the bag holds it"
    );
    assert_eq!(world.carries(1, quests::item_named("Rope Block")), 1);

    let copper = world.copper(1);
    let events = world.turn_in(1, osk_npc(), rope_quest(), 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.log(1).is_completed(rope_quest()));
    assert_eq!(
        world.carries(1, quests::item_named("Rope Block")),
        0,
        "Osk has it back"
    );
    assert_eq!(world.copper(1), copper + 20);
}

#[test]
fn the_fords_three_stakes_are_surveyed_and_reported_to_osk() {
    let mut world = World::new(&[(1, region_done(&[])), (2, region_done(&[71]))]);
    // The survey follows the rope.
    assert_eq!(
        refusal(&world.try_accept(1, osk_npc(), reckoning_quest())),
        Some(ErrorCode::InvalidQuest)
    );
    world.accept(2, osk_npc(), reckoning_quest());
    // Reporting before the survey is done is refused.
    let events = world.turn_in(2, osk_npc(), reckoning_quest(), 0);
    assert_eq!(refusal(&events), Some(ErrorCode::QuestIncomplete));
    for (index, stake) in [
        quests::spot_named("the ford's north stake"),
        quests::spot_named("the ford's middle stake"),
        quests::spot_named("the ford's south stake"),
    ]
    .into_iter()
    .enumerate()
    {
        let events = world.inspect(2, stake);
        assert_eq!(refusal(&events), None, "{events:?}");
        assert_eq!(world.progress(2, reckoning_quest())[index], 1);
    }
    // A stake inspected again credits nothing twice.
    let events = world.inspect(2, quests::spot_named("the ford's middle stake"));
    assert_eq!(refusal(&events), Some(ErrorCode::InvalidQuest));
    world.reload(2);
    assert_eq!(world.progress(2, reckoning_quest()), [1, 1, 1]);
    let events = world.turn_in(2, osk_npc(), reckoning_quest(), 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.log(2).is_completed(reckoning_quest()));
}

#[test]
fn wynnes_brake_wheel_is_carried_from_the_cart_and_fitted_at_her_mill() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    // No quest, no crate.
    assert_eq!(
        refusal(&world.lift(1, fenford::CRATED_WHEEL)),
        Some(ErrorCode::InvalidQuest)
    );
    world.accept(1, wynne_npc(), mill_wheel_quest());
    assert!(
        world
            .zone
            .construction(fenford::BRAKE_WHEEL)
            .unwrap()
            .raised
            .is_none()
    );
    let events = world.lift(1, fenford::CRATED_WHEEL);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.zone.carried_load(1), Some(LoadKind::Crate));
    // Wynne takes no crate from the player's arms: it is fitted at the mill.
    assert_eq!(world.progress(1, mill_wheel_quest()), [0]);
    let piece = world
        .zone
        .content()
        .pieces()
        .iter()
        .find(|candidate| candidate.id == fenford::BRAKE_WHEEL)
        .unwrap()
        .clone();
    let [px, _, pz] = piece.position;
    world.stand_at(1, [px, pz - piece.half_extents[2] - 120]);
    let events = world.send(1, ZoneCommand::SetDown);
    assert_eq!(refusal(&events), None, "{events:?}");
    world.zone.advance_tick().unwrap();
    world.zone.advance_tick().unwrap();
    assert!(
        world
            .zone
            .construction(fenford::BRAKE_WHEEL)
            .unwrap()
            .raised
            .is_some(),
        "the wheel stands"
    );
    assert_eq!(world.zone.carried_load(1), None);
    assert_eq!(world.progress(1, mill_wheel_quest()), [1]);
    world.reload(1);
    let events = world.turn_in(1, wynne_npc(), mill_wheel_quest(), 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.log(1).is_completed(mill_wheel_quest()));
}

#[test]
fn spring_water_is_carried_on_foot_from_the_alders_to_hob_ferris() {
    let mut world = World::new(&[(1, region_done(&[]))]);
    world.accept(1, HOB, water_quest());
    let events = world.lift(1, fenford::SPRING_JUG);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.zone.carried_load(1), Some(LoadKind::WaterJug));
    // No waystone carries the jug: both hands hold it.
    let events = world.send(
        1,
        ZoneCommand::UseWaystone {
            waystone: mmorpg_greyhaven::GREYHAVEN_OUTPOST,
        },
    );
    assert_eq!(refusal(&events), Some(ErrorCode::HandsFull));
    assert_eq!(world.zone.carried_load(1), Some(LoadKind::WaterJug));
    // Set down on the way (a fight) and lifted again where it stands.
    world.stand_at(1, [100_500, 21_500]);
    let events = world.send(1, ZoneCommand::SetDown);
    assert_eq!(refusal(&events), None, "{events:?}");
    // Hob takes nothing from empty arms.
    let events = world.act(1, HOB);
    assert_eq!(refusal(&events), Some(ErrorCode::NotCarrying));
    world.stand_at(1, [100_500, 21_500]);
    let events = world.send(1, ZoneCommand::Lift { source: None });
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.zone.carried_load(1), Some(LoadKind::WaterJug));

    let events = world.act(1, HOB);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(world.zone.carried_load(1), None);
    assert_eq!(world.progress(1, water_quest()), [1]);
    let events = world.turn_in(1, HOB, water_quest(), 0);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(world.log(1).is_completed(water_quest()));
}

#[test]
fn the_smugglers_token_goes_to_the_watch_or_is_left_for_osk_and_each_pays_its_own() {
    let mut world = World::new(&[(1, region_done(&[71])), (2, region_done(&[71]))]);
    for player in [1, 2] {
        world.accept(player, osk_npc(), token_quest());
        // Corwin hears nothing before the shipment is found and its owner questioned.
        let events = world.decide(player, CORWIN, 1);
        assert_eq!(refusal(&events), Some(ErrorCode::InvalidQuest));
        let events = world.inspect(player, quests::spot_named("the alder roots"));
        assert_eq!(refusal(&events), None, "{events:?}");
        assert_eq!(
            world.carries(player, quests::item_named("Smuggler's Token")),
            1
        );
        let events = world.act(player, TEAGUE);
        assert_eq!(refusal(&events), None, "{events:?}");
        // The find counts from the bag, so the log stores zero for it.
        assert_eq!(world.progress(player, token_quest()), [0, 1, 0]);
    }
    // The client names what each option pays at the turn-in.
    let quest = world.zone.content().quest(token_quest()).unwrap().clone();
    assert_eq!(
        quest
            .decision
            .iter()
            .map(|option| option.reward)
            .collect::<Vec<_>>(),
        [20, 10]
    );

    for (player, option) in [(1, 1), (2, 2)] {
        let events = world.decide(player, CORWIN, option);
        assert_eq!(refusal(&events), None, "{events:?}");
        // Decided once: deciding again changes nothing.
        let events = world.decide(player, CORWIN, 3 - option);
        assert_eq!(refusal(&events), Some(ErrorCode::InvalidQuest));
        assert_eq!(world.progress(player, token_quest()), [0, 1, option]);
    }
    // Each outcome pays the quest's 15 copper and its own reward, once, at the turn-in.
    for (player, option, bonus) in [(1, 1, 20), (2, 2, 10)] {
        let copper = world.copper(player);
        let events = world.turn_in(player, osk_npc(), token_quest(), 0);
        assert_eq!(refusal(&events), None, "player {player}: {events:?}");
        assert_eq!(world.copper(player), copper + 15 + bonus);
        assert_eq!(world.log(player).outcome(token_quest()), Some(option));
        assert_eq!(
            world.carries(player, quests::item_named("Smuggler's Token")),
            0
        );
        let events = world.turn_in(player, osk_npc(), token_quest(), 0);
        assert_eq!(refusal(&events), Some(ErrorCode::InvalidQuest));
        assert_eq!(world.copper(player), copper + 15 + bonus);
    }
    // The Watch took Teague for the first player only; the outcome stays with the character.
    assert!(world.zone.npc_departed(1, TEAGUE));
    assert!(!world.zone.npc_departed(2, TEAGUE));
    world.reload(1);
    assert_eq!(world.log(1).outcome(token_quest()), Some(1));
    assert!(world.zone.npc_departed(1, TEAGUE));
}
