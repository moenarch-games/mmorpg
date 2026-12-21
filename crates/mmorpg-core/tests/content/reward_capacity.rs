//! Reward capacity never aborts a tick (#1112, Atlas 3.2.i1112): zone payouts that do not fit
//! a tick wait in the canonical deferred backlog, are paid oldest first within a bounded number
//! of ticks, survive recovery exactly, and a zone whose receipt bound is exhausted keeps
//! ticking until room frees.
use std::sync::Arc;

use mmorpg_core::{
    CanonicalZoneSnapshot, CreatureAi, EntityRef, MAX_PLAYERS_PER_ZONE, PlayerId, RewardKey,
    ThreatEntry, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_greyhaven::incidents::raid as tuning;

/// A zone at a late tick with reward tracking at `(known, grants)` and `players` players at the
/// barn, each having discovered every area so only raid rewards count.
fn zone_with(players: u32, known: u32, grants: u16) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.enable_reward_tracking(known, grants).unwrap();
    for player in 1..=players {
        zone.add_player(player).unwrap();
    }
    let mut state = zone.snapshot().unwrap();
    state.tick = 100_000;
    for (index, player) in (0_i32..).zip(state.players.iter_mut()) {
        // A row of defenders a little apart, west of the barn.
        player.position = mmorpg_core::physics::from_units([
            6_900 + 60 * (index % 16),
            1_190,
            3_000 + 60 * (index / 16),
        ]);
        player.discoveries = zone.content().discoveries().iter().copied().collect();
    }
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

fn restored(
    zone: &ZoneSimulation,
    edit: impl FnOnce(&mut CanonicalZoneSnapshot),
) -> ZoneSimulation {
    let mut state = zone.snapshot().unwrap();
    edit(&mut state);
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

/// Starts a raid whose first raider was struck by every one of `defenders`.
fn defended_raid(zone: &ZoneSimulation, defenders: &[PlayerId]) -> ZoneSimulation {
    let mut zone = restored(zone, |_| {});
    assert!(zone.begin_raid().unwrap());
    restored(&zone, |state| {
        let raider = state
            .creatures
            .iter_mut()
            .find(|creature| creature.raid.is_some())
            .unwrap();
        raider.ai = CreatureAi::Engaged;
        raider.threat = defenders
            .iter()
            .map(|&player| ThreatEntry {
                entity: EntityRef::Player(player),
                threat: 5,
            })
            .collect();
    })
}

fn copper(zone: &ZoneSimulation, player: PlayerId) -> u32 {
    zone.snapshot()
        .unwrap()
        .players
        .iter()
        .find(|record| record.player_id == player)
        .unwrap()
        .copper
}

#[test]
fn a_payout_to_more_players_than_the_tick_bound_pays_everyone_and_recovers_exactly() {
    const PLAYERS: u32 = 10;
    const TICK_GRANTS: u16 = 4;
    let defenders: Vec<PlayerId> = (1..=PLAYERS).collect();
    let mut zone = defended_raid(&zone_with(PLAYERS, 4_096, TICK_GRANTS), &defenders);
    zone.advance_tick().unwrap();
    assert_eq!(zone.raid().rewarded, defenders);
    let history = zone.reward_history().unwrap();
    assert_eq!(history.grants.len(), usize::from(TICK_GRANTS));
    assert_eq!(history.deferred.len(), 6, "the rest wait for later ticks");
    assert_eq!(
        defenders
            .iter()
            .filter(|&&player| copper(&zone, player) == tuning().reward_copper)
            .count(),
        4
    );

    // Recovery mid-backlog continues exactly like the unbroken run.
    let mut recovered = restored(&zone, |_| {});
    assert_eq!(recovered.snapshot().unwrap(), zone.snapshot().unwrap());
    let ticks = (PLAYERS as usize).div_ceil(usize::from(TICK_GRANTS)) - 1;
    for _ in 0..ticks {
        zone.advance_tick().unwrap();
        recovered.advance_tick().unwrap();
        assert_eq!(recovered.snapshot().unwrap(), zone.snapshot().unwrap());
        assert!(zone.tick_work().deferred_rewards_visited <= usize::from(TICK_GRANTS));
    }
    assert!(zone.reward_history().unwrap().deferred.is_empty());
    for &player in &defenders {
        assert_eq!(
            copper(&zone, player),
            tuning().reward_copper,
            "player {player} paid once"
        );
        assert!(!zone.reward_history().unwrap().allows(
            player,
            RewardKey::RaidParticipation {
                incident: zone.raid().active.as_ref().unwrap().id
            }
        ));
    }
    zone.advance_tick().unwrap();
    assert_eq!(zone.tick_work().deferred_rewards_visited, 0);
}

#[test]
fn a_full_zone_with_full_receipt_sets_keeps_ticking_and_pays_once_room_frees() {
    const PER_PLAYER: u32 = 2;
    let players = u32::try_from(MAX_PLAYERS_PER_ZONE).unwrap();
    let mut zone = zone_with(players, players * PER_PLAYER, 16);
    for player in 1..=players {
        for incident in 1..=PER_PLAYER {
            zone.load_reward_receipt(player, RewardKey::RaidDefence { incident })
                .unwrap();
        }
    }
    assert!(!zone.reward_history().unwrap().fits(1));
    assert!(
        zone.load_reward_receipt(1, RewardKey::Cache { cache: 1 })
            .is_err(),
        "a further stored receipt would refuse its admission"
    );

    let defenders: Vec<PlayerId> = (1..=8).collect();
    let mut zone = defended_raid(&zone, &defenders);
    for _ in 0..5 {
        zone.advance_tick().unwrap();
    }
    assert_eq!(
        zone.reward_history().unwrap().deferred.len(),
        defenders.len()
    );
    assert!(defenders.iter().all(|&player| copper(&zone, player) == 0));

    // Players leaving free their receipts; the waiting payouts are paid on the next tick.
    for player in players - 3..=players {
        assert!(zone.remove_player(player));
    }
    zone.advance_tick().unwrap();
    assert!(zone.reward_history().unwrap().deferred.is_empty());
    assert!(
        defenders
            .iter()
            .all(|&player| copper(&zone, player) == tuning().reward_copper)
    );
}

/// The first player whose raid payout waits in the backlog.
fn waiting_player(zone: &ZoneSimulation) -> PlayerId {
    zone.reward_history()
        .unwrap()
        .deferred
        .first()
        .unwrap()
        .grant
        .player
}

#[test]
fn a_departing_player_is_paid_its_waiting_payout_past_the_tick_bound_and_recovers() {
    const TICK_GRANTS: u16 = 4;
    let defenders: Vec<PlayerId> = (1..=10).collect();
    let mut zone = defended_raid(&zone_with(10, 4_096, TICK_GRANTS), &defenders);
    zone.advance_tick().unwrap();
    let leaving = waiting_player(&zone);
    assert_eq!(copper(&zone, leaving), 0);
    let waiting = zone.reward_history().unwrap().deferred.len();

    // A logout pays it at once (#1153), past the tick's grant bound, and spends its receipt.
    assert_eq!(zone.pay_departing_rewards(leaving).unwrap(), 1);
    assert_eq!(copper(&zone, leaving), tuning().reward_copper);
    let history = zone.reward_history().unwrap();
    assert_eq!(history.grants.len(), usize::from(TICK_GRANTS) + 1);
    assert_eq!(
        history.deferred.len(),
        waiting - 1,
        "the others keep their place"
    );
    assert!(
        history
            .deferred
            .iter()
            .all(|entry| entry.grant.player != leaving)
    );
    let incident = zone.raid().active.as_ref().unwrap().id;
    assert!(!history.allows(leaving, RewardKey::RaidParticipation { incident }));
    // Nothing more is waiting for it, so a second call pays nothing.
    assert_eq!(zone.pay_departing_rewards(leaving).unwrap(), 0);

    // The over-bound tick restores exactly, and the rest are paid as before.
    let mut recovered = restored(&zone, |_| {});
    assert_eq!(recovered.snapshot().unwrap(), zone.snapshot().unwrap());
    assert!(zone.remove_player(leaving));
    assert!(recovered.remove_player(leaving));
    for _ in 0..3 {
        zone.advance_tick().unwrap();
        recovered.advance_tick().unwrap();
        assert_eq!(recovered.snapshot().unwrap(), zone.snapshot().unwrap());
    }
    assert!(zone.reward_history().unwrap().deferred.is_empty());
    for &player in defenders.iter().filter(|&&player| player != leaving) {
        assert_eq!(
            copper(&zone, player),
            tuning().reward_copper,
            "player {player} paid once"
        );
    }
}

#[test]
fn a_handoff_pays_the_waiting_payout_and_freezes_once_it_has_committed() {
    let defenders: Vec<PlayerId> = (1..=10).collect();
    let mut zone = defended_raid(&zone_with(10, 4_096, 4), &defenders);
    // Characters a host can capture have chosen their class.
    for &player in &defenders {
        zone.apply_command(
            player,
            1,
            mmorpg_core::ZoneCommand::ChooseClass { class: 0, sex: 0 },
        )
        .unwrap();
    }
    zone.advance_tick().unwrap();
    let leaving = waiting_player(&zone);
    let destination = mmorpg_core::CharacterLocation {
        zone_id: ZoneId::new(2),
        position: [0, 0, 0],
        facing: 0,
    };
    let character = mmorpg_core::CharacterId::new("leaving").unwrap();
    let transfer = mmorpg_core::TransferId::new(1).unwrap();
    // The first freeze pays it ahead of the backlog, and waits for that grant to commit.
    assert!(
        zone.freeze_for_transfer(leaving, character.clone(), transfer, destination)
            .is_err()
    );
    assert_eq!(copper(&zone, leaving), tuning().reward_copper);
    assert!(
        zone.reward_history()
            .unwrap()
            .deferred
            .iter()
            .all(|entry| entry.grant.player != leaving)
    );
    // The host commits the tick and retries: the freeze carries the reward in its record.
    zone.advance_tick().unwrap();
    let frozen = zone
        .freeze_for_transfer(leaving, character, transfer, destination)
        .unwrap();
    assert_eq!(frozen.record.copper, tuning().reward_copper);
}

#[test]
fn a_payout_beyond_a_full_backlog_is_withheld_and_its_player_told() {
    // Player 11 waits for a full backlog of cart payouts, paid one a tick.
    let zone = zone_with(11, 4_096, 1);
    let mut zone = restored(&zone, |state| {
        let history = state.rewards.as_mut().unwrap();
        for incident in 1..=u32::try_from(mmorpg_core::MAX_DEFERRED_REWARDS).unwrap() {
            history.deferred.insert(mmorpg_core::DeferredReward {
                since: 1,
                grant: mmorpg_core::RewardGrant {
                    player: 11,
                    key: RewardKey::CartDefence {
                        incident: 1_000 + incident,
                    },
                },
                payout: mmorpg_core::RewardPayout {
                    experience: 0,
                    copper: 1,
                },
            });
        }
    });
    let defenders: Vec<PlayerId> = (1..=10).collect();
    zone = defended_raid(&zone, &defenders);
    zone.advance_tick().unwrap();
    // One backlog entry paid made room for one raid payout; the other nine were withheld.
    assert_eq!(
        zone.reward_history().unwrap().deferred.len(),
        mmorpg_core::MAX_DEFERRED_REWARDS
    );
    let told = defenders
        .iter()
        .filter(|&&player| {
            zone.snapshot_for_player(player)
                .unwrap()
                .events
                .iter()
                .any(|event| {
                    matches!(
                        event,
                        mmorpg_core::ZoneEvent::Error {
                            code: mmorpg_core::ErrorCode::RewardsWithheld,
                            ..
                        }
                    )
                })
        })
        .count();
    assert_eq!(told, defenders.len() - 1);
}
