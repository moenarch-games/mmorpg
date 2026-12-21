//! Deterministic work samples of `zone-transit-tick` in `.performance/contract.json` (#1139),
//! printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! One committed tick's transit bookkeeping in a durable zone's storage worker
//! (`persistence::hosted`, as its `tick` runs it): [`transit::freezes`] reads the tick's
//! journal, one command per live character plus one freeze per `frozen` character,
//! [`transit::carry`] keeps the freezes the batch's snapshot does not show yet (#1546), and
//! [`transit::step`] decides every binding. Work is linear in bindings and journal records;
//! frozen characters add only their freeze records.
use game_server::{CommandLane, ReplayRecord};
use mmorpg_core::TransferId;
use mmorpg_game_server::freeze_input;
use mmorpg_game_server::transit::{self, Presence, Transit, TransitWork};

const TICK: u64 = 120;

fn zone_transit_tick(bindings: u32, frozen: u32) -> Result<String, Box<dyn std::error::Error>> {
    let mut journal = Vec::new();
    for player_id in 1..=bindings {
        if player_id <= frozen {
            let transfer = TransferId::new(u64::from(player_id))?;
            journal.push(ReplayRecord::HostInputApplied {
                tick: TICK,
                player_id,
                payload: freeze_input(transfer),
            });
        } else {
            journal.push(ReplayRecord::CommandApplied {
                tick: TICK,
                player_id,
                lane: CommandLane::Datagram,
                sequence: 1,
                payload: vec![0; 16],
            });
        }
    }
    let mut work = TransitWork::default();
    let freezes = transit::freezes(&journal, &mut work);
    // The batch's snapshot may still hold every frozen player live (#1546): the worst case
    // reads every binding's player once to carry the freezes into the next batch.
    let carried = transit::carry(freezes.clone(), 1..=bindings, &mut work);
    assert_eq!(carried.len(), freezes.len(), "every freeze is carried");
    let mut held = 0;
    for player_id in 1..=bindings {
        let presence = if freezes.contains_key(&player_id) {
            Presence::Absent
        } else {
            Presence::Live
        };
        let (transit, _) = transit::step(
            Transit::Resident,
            true,
            presence,
            freezes.get(&player_id).copied(),
            &mut work,
        )?;
        held += u32::from(transit != Transit::Resident);
    }
    assert_eq!(held, frozen, "every frozen character is held");
    Ok(format!(
        "{{\"dimensions\":{{\"bindings\":{bindings},\"frozen\":{frozen}}},\"metrics\":{{\"bindings_visited\":{},\"replay_records_scanned\":{},\"live_players_indexed\":{}}}}}",
        work.bindings_visited, work.replay_records_scanned, work.live_players_indexed
    ))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = [(16, 1), (128, 1), (1024, 1), (128, 16), (128, 64)]
        .into_iter()
        .map(|(bindings, frozen)| zone_transit_tick(bindings, frozen))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"zone-transit-tick\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
