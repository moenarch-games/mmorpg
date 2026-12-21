//! Deterministic work samples of `zone-diagnostics-tick` in `.performance/contract.json`
//! (#1496), printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! What opt-in playtest diagnostics add to a zone: each tick the adapter adds the tick's
//! own work counters to its [`ZoneDiagnostics`], and each player projection adds the
//! projection's counters (a fixed number of relaxed atomic updates each, whatever the
//! zone holds). Without diagnostics the adapter does neither.
use mmorpg_game_server::diagnostics::{
    DiagnosticsWork, ProjectionReading, TickReading, ZoneDiagnostics,
};

const TICKS: u64 = 30;

fn zone_diagnostics_tick(players: u32, creatures: u32) -> String {
    let zone = ZoneDiagnostics::default();
    let mut work = DiagnosticsWork::default();
    let players_count = usize::try_from(players).expect("fits");
    let creatures_count = usize::try_from(creatures).expect("fits");
    for _ in 0..TICKS {
        zone.record_tick(
            TickReading {
                players: players_count,
                creature_ai_evaluations: creatures_count,
                creatures_visited: creatures_count,
                physics_moving: players_count + creatures_count,
                player_swings: players_count,
                projectiles: players_count,
                damage_applications: players_count + creatures_count,
                ..TickReading::default()
            },
            &mut work,
        );
        // One projection per player and tick.
        for _ in 0..players {
            zone.record_projection(
                ProjectionReading {
                    candidates_tested: players_count + creatures_count,
                    relevant: players_count,
                    entity_records: players_count,
                    payload_bytes: 900,
                },
                &mut work,
            );
        }
    }
    let projections = TICKS * u64::from(players);
    format!(
        "{{\"dimensions\":{{\"players\":{players},\"creatures\":{creatures}}},\"metrics\":{{\"atomic_updates_per_tick\":{},\"atomic_updates_per_projection\":{}}}}}",
        work.tick_updates / TICKS,
        work.projection_updates / projections
    )
}

fn main() {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples: Vec<_> = [(4, 64), (16, 64), (64, 64), (16, 16), (16, 256)]
        .into_iter()
        .map(|(players, creatures)| zone_diagnostics_tick(players, creatures))
        .collect();
    println!(
        "{{\"operations\":[{{\"id\":\"zone-diagnostics-tick\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
}
