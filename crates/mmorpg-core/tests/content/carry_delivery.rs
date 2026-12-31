//! Carried loads (#1077) and the Core Vale's first delivery, *The Last Sack* (#1019 slot 43): the
//! zone lets a player lift the last sack off the Wolfrun cart only for an open delivery, keeps
//! both hands busy while it is carried (no weapon, ability, roll or second load), lets it be set
//! down and lifted again, and takes it from the player's arms at Farmer Osric Mill's. A lost load
//! is fetched again from the cart; the load survives a canonical snapshot and is set down when its
//! carrier leaves, and the saved character never holds it.
use super::quest_player::{Player, chain_to, turned_in};
use super::quest_world::refusal;

use std::sync::Arc;

use mmorpg_core::{
    CharacterId, ErrorCode, FightAim, FightInput, LoadKind, LoadSpotId, PLACED_LOAD_TICKS,
    ZoneCommand, ZoneEvent, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::quests;

impl Player {
    fn lift(&mut self, source: Option<LoadSpotId>) -> Vec<ZoneEvent> {
        self.send(ZoneCommand::Lift { source })
    }

    fn beside_cart(&mut self) {
        let at = self
            .zone
            .content()
            .load_spot(quests::load_named("the last sack"))
            .unwrap()
            .at;
        self.stand_at([at[0] + 150, at[2] + 150]);
    }

    fn carried(&self) -> Option<LoadKind> {
        self.zone.carried_load(1)
    }

    /// What the viewer's own projected record says it carries.
    fn projected(&self) -> Option<LoadKind> {
        self.zone.snapshot_for_player(1).unwrap().entities[0]
            .flags
            .load
    }
}

/// A level 3 Warden who has read Hilda's ledger (*The Tanner's Ledger*), beside the Tanner.
fn porter() -> Player {
    let read = chain_to(quests::quest_named("The Tanner's Ledger"));
    Player::saved(3, turned_in(read), quests::npc_named("Tanner Hilda Brook"))
}

/// A porter with *The Last Sack* accepted from Hilda.
fn porter_on_the_last_sack() -> Player {
    let mut player = porter();
    let events = player.send(ZoneCommand::AcceptQuest {
        npc: quests::npc_named("Tanner Hilda Brook"),
        quest: quests::quest_named("The Last Sack").get(),
    });
    assert_eq!(refusal(&events), None, "{events:?}");
    player
}

#[test]
fn the_last_sack_is_carried_from_the_wolfrun_cart_to_osric() {
    let mut player = porter();
    // Before the quest the cart hands nobody a sack.
    player.beside_cart();
    assert_eq!(
        refusal(&player.lift(Some(quests::load_named("the last sack")))),
        Some(ErrorCode::InvalidQuest)
    );
    player.beside(quests::npc_named("Tanner Hilda Brook"));
    let events = player.send(ZoneCommand::AcceptQuest {
        npc: quests::npc_named("Tanner Hilda Brook"),
        quest: quests::quest_named("The Last Sack").get(),
    });
    assert_eq!(refusal(&events), None, "{events:?}");
    // From the Outpost the cart is out of reach, and an unknown source is no target.
    assert_eq!(
        refusal(&player.lift(Some(quests::load_named("the last sack")))),
        Some(ErrorCode::OutOfRange)
    );
    assert_eq!(
        refusal(&player.lift(Some(LoadSpotId::new(999)))),
        Some(ErrorCode::InvalidTarget)
    );
    assert_eq!(player.carried(), None);

    // At the cart the sack goes into both arms, and the projection shows it.
    player.beside_cart();
    let events = player.lift(Some(quests::load_named("the last sack")));
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(player.carried(), Some(LoadKind::Sack));
    assert_eq!(player.projected(), Some(LoadKind::Sack));
    // One load at a time.
    assert_eq!(
        refusal(&player.lift(Some(quests::load_named("the last sack")))),
        Some(ErrorCode::HandsFull)
    );

    // Osric takes it from the porter's arms; the delivery is done and the load gone.
    player.beside(quests::OSRIC_MILL);
    let events = player.send(ZoneCommand::QuestAction {
        npc: quests::OSRIC_MILL,
    });
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(player.carried(), None);
    assert!(player.zone.load(1).is_none());
    assert_eq!(
        player
            .log()
            .entry(quests::quest_named("The Last Sack"))
            .unwrap()
            .progress[0],
        1
    );
    let events = player.send(ZoneCommand::CompleteQuest {
        npc: quests::OSRIC_MILL,
        quest: quests::quest_named("The Last Sack").get(),
        choice: 0,
    });
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(
        player
            .log()
            .is_completed(quests::quest_named("The Last Sack"))
    );
    // Done, the cart has nothing more for this porter.
    player.beside_cart();
    assert_eq!(
        refusal(&player.lift(Some(quests::load_named("the last sack")))),
        Some(ErrorCode::InvalidQuest)
    );
}

#[test]
fn both_hands_are_busy_while_a_load_is_carried() {
    let mut player = porter_on_the_last_sack();
    player.beside_cart();
    // Lifting sheathes a drawn weapon.
    player.send(ZoneCommand::SetWeaponDrawn(true));
    assert!(
        player
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .weapon_drawn
    );
    let events = player.lift(Some(quests::load_named("the last sack")));
    assert_eq!(refusal(&events), None, "{events:?}");
    assert!(
        !player
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .weapon_drawn
    );

    let fight = |input| ZoneCommand::Fight {
        input,
        aim: FightAim::default(),
    };
    // No weapon, basic attack, charge, ability, seat or dodge roll while carrying, each refused with
    // the actionable reason.
    for command in [
        ZoneCommand::SetWeaponDrawn(true),
        fight(FightInput::Basic),
        fight(FightInput::Hold),
        fight(FightInput::Ability(0)),
        ZoneCommand::Sit { seat: None },
        ZoneCommand::Roll,
    ] {
        let events = player.send(command);
        assert_eq!(
            refusal(&events),
            Some(ErrorCode::HandsFull),
            "{command:?}: {events:?}"
        );
    }
    let snapshot = player.zone.snapshot_for_player(1).unwrap();
    assert!(!snapshot.viewer.weapon_drawn);
    assert_eq!(
        snapshot.entities[0].flags.traversal,
        mmorpg_core::TraversalView::Free
    );
    assert_eq!(player.carried(), Some(LoadKind::Sack));
}

#[test]
fn a_set_down_sack_is_lifted_again_or_fetched_anew() {
    let mut player = porter_on_the_last_sack();
    // Nothing to set down yet.
    assert_eq!(
        refusal(&player.send(ZoneCommand::SetDown)),
        Some(ErrorCode::NotCarrying)
    );
    player.beside_cart();
    player.lift(Some(quests::load_named("the last sack")));
    let events = player.send(ZoneCommand::SetDown);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(player.carried(), None);
    let placed = player.zone.load(1).unwrap().placed.unwrap();
    // Everyone nearby sees it on the ground; this porter may lift it again.
    let loads = player.zone.snapshot_for_player(1).unwrap().loads;
    assert_eq!(loads.len(), 1);
    assert_eq!(
        (loads[0].kind, loads[0].own, loads[0].at),
        (LoadKind::Sack, true, placed.at)
    );

    // Osric takes no empty arms.
    player.beside(quests::OSRIC_MILL);
    assert_eq!(
        refusal(&player.send(ZoneCommand::QuestAction {
            npc: quests::OSRIC_MILL
        })),
        Some(ErrorCode::NotCarrying)
    );
    // Lifted again only beside it.
    assert_eq!(refusal(&player.lift(None)), Some(ErrorCode::OutOfRange));
    player.stand_at([placed.at[0] + 80, placed.at[2]]);
    let events = player.lift(None);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(player.carried(), Some(LoadKind::Sack));

    // Set down and left too long, it is gone; the cart has another, so the quest goes on.
    player.send(ZoneCommand::SetDown);
    for _ in 0..PLACED_LOAD_TICKS {
        player.zone.advance_tick().unwrap();
    }
    assert!(player.zone.load(1).is_none());
    assert_eq!(refusal(&player.lift(None)), Some(ErrorCode::InvalidTarget));
    player.beside_cart();
    let events = player.lift(Some(quests::load_named("the last sack")));
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(player.carried(), Some(LoadKind::Sack));

    // Abandoning the delivery takes the load away with it.
    player.send(ZoneCommand::AbandonQuest {
        quest: quests::quest_named("The Last Sack").get(),
    });
    assert!(player.zone.load(1).is_none());
}

#[test]
fn a_carried_load_replays_from_a_snapshot_and_is_set_down_at_logout() {
    let mut player = porter_on_the_last_sack();
    player.beside_cart();
    player.lift(Some(quests::load_named("the last sack")));
    // A restored zone carries the load on, tick for tick like the original.
    let state = player.zone.snapshot().unwrap();
    assert_eq!(state.loads.len(), 1);
    let mut restored =
        ZoneSimulation::from_snapshot(state.clone(), Arc::clone(player.zone.content())).unwrap();
    assert_eq!(restored.snapshot().unwrap(), state);
    for zone in [&mut player.zone, &mut restored] {
        zone.apply_command(1, 100, ZoneCommand::SetDown).unwrap();
        for _ in 0..5 {
            zone.advance_tick().unwrap();
        }
    }
    assert_eq!(
        restored.snapshot().unwrap(),
        player.zone.snapshot().unwrap()
    );
    player
        .zone
        .apply_command(1, 101, ZoneCommand::Lift { source: None })
        .unwrap();
    player.zone.advance_tick().unwrap();
    assert_eq!(player.carried(), Some(LoadKind::Sack));
    player.sequence = 101;

    // The saved character holds no load; leaving sets it down where the porter stood.
    let record = player
        .zone
        .capture_character(1, CharacterId::new("porter").unwrap())
        .unwrap();
    assert!(player.zone.remove_player(1));
    let placed = player.zone.load(1).unwrap().placed.unwrap();
    // Back in the zone, the porter finds the sack where it was left.
    player.zone.admit_character(1, &record).unwrap();
    player.zone.advance_tick().unwrap();
    assert_eq!(player.carried(), None);
    player.stand_at([placed.at[0] + 80, placed.at[2]]);
    let events = player.lift(None);
    assert_eq!(refusal(&events), None, "{events:?}");
    assert_eq!(player.carried(), Some(LoadKind::Sack));
}

/// The world a checkpoint saves (#40) treats a carrier as leaving: its load is set down where it
/// stands, or gone without footing, and the saved world can be restored.
#[test]
fn a_playerless_snapshot_sets_a_carried_load_down_as_a_departure_does() {
    let mut player = porter_on_the_last_sack();
    player.beside_cart();
    player.lift(Some(quests::load_named("the last sack")));
    let content = Arc::clone(player.zone.content());
    let departed = |zone: &ZoneSimulation| {
        let state = zone.snapshot().unwrap();
        let mut copy = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
        assert!(copy.remove_player(1));
        copy.snapshot().unwrap()
    };

    assert_eq!(player.carried(), Some(LoadKind::Sack));
    let standing = player.zone.playerless_snapshot().unwrap();
    assert!(ZoneSimulation::from_snapshot(standing.clone(), Arc::clone(&content)).is_ok());
    assert!(standing.loads[0].placed.is_some());
    assert_eq!(standing, departed(&player.zone));

    // In a jump there is no footing.
    player.send(ZoneCommand::Jump);
    for _ in 0..3 {
        player.zone.advance_tick().unwrap();
    }
    assert_eq!(player.carried(), Some(LoadKind::Sack));
    let airborne = player.zone.playerless_snapshot().unwrap();
    assert!(ZoneSimulation::from_snapshot(airborne.clone(), Arc::clone(&content)).is_ok());
    assert!(airborne.loads.is_empty());
    assert_eq!(airborne, departed(&player.zone));
}
