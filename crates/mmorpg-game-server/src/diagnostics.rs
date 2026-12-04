//! Opt-in playtest diagnostics (#1496): the zone's own gameplay work, beside the
//! generic server runtime measurements `game-server` attributes (ticks, projections,
//! commits, transport), for the incident capture of a durable host.
//!
//! [`ZoneDiagnostics`] is a fixed set of relaxed atomics a zone's adapter adds its
//! tick and projection work to while a host has diagnostics enabled; without them the
//! adapter holds `None` and does no work at all. The counters are cumulative and
//! numeric: nothing per player, no identity, chat, commands or payloads. They never
//! enter canonical state, replay, projections or the wire, so attaching them changes
//! no outcome. The per-tick and per-projection cost is the `zone-diagnostics-tick`
//! operation of `.performance/contract.json`.
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "postgres")]
pub mod incident;

/// Deterministic work counters of the recording (`zone-diagnostics-tick` in
/// `.performance/contract.json`): atomic updates per recorded tick and per recorded
/// projection. Nothing is timed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DiagnosticsWork {
    pub tick_updates: u64,
    pub projection_updates: u64,
}

/// One zone's cumulative gameplay work since diagnostics were attached.
#[derive(Debug, Default)]
pub struct ZoneDiagnostics {
    ticks: AtomicU64,
    players: AtomicU64,
    creature_ai_evaluations: AtomicU64,
    creatures_visited: AtomicU64,
    physics_moving: AtomicU64,
    physics_mover_pairs: AtomicU64,
    interest_allocations: AtomicU64,
    projections: AtomicU64,
    interest_candidates: AtomicU64,
    /// The most units one projection found inside its interest radius since the last
    /// [`ZoneDiagnostics::read`]: the zone's peak local density.
    peak_relevant: AtomicU64,
    entity_records: AtomicU64,
    projection_bytes: AtomicU64,
}

/// What one completed zone tick did, read from its own work counters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TickReading {
    pub players: usize,
    pub creature_ai_evaluations: usize,
    pub creatures_visited: usize,
    pub physics_moving: usize,
    pub physics_mover_pairs: usize,
    pub interest_allocations: usize,
}

impl TickReading {
    #[must_use]
    pub fn of(zone: &mmorpg_core::ZoneSimulation) -> Self {
        let work = zone.tick_work();
        let physics = work.physics.unwrap_or_default();
        Self {
            players: zone.player_count(),
            creature_ai_evaluations: work.creature_ai_evaluations,
            creatures_visited: work.creatures_visited,
            physics_moving: physics.moving,
            physics_mover_pairs: physics.mover_pairs,
            interest_allocations: work.interest_query_allocations,
        }
    }
}

/// What one player projection did, read from its own work counters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProjectionReading {
    pub candidates_tested: usize,
    pub relevant: usize,
    pub entity_records: usize,
    pub payload_bytes: usize,
}

/// A copy of the cumulative counters; `peak_relevant` covers the time since the last read.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ZoneWorkTotals {
    pub ticks: u64,
    pub players: u64,
    pub creature_ai_evaluations: u64,
    pub creatures_visited: u64,
    pub physics_moving: u64,
    pub physics_mover_pairs: u64,
    pub interest_allocations: u64,
    pub projections: u64,
    pub interest_candidates: u64,
    pub peak_relevant: u64,
    pub entity_records: u64,
    pub projection_bytes: u64,
}

fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

impl ZoneDiagnostics {
    /// Adds one completed tick: a fixed number of relaxed updates, whatever the zone holds.
    pub fn record_tick(&self, reading: TickReading, work: &mut DiagnosticsWork) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        self.players
            .store(count(reading.players), Ordering::Relaxed);
        self.creature_ai_evaluations
            .fetch_add(count(reading.creature_ai_evaluations), Ordering::Relaxed);
        self.creatures_visited
            .fetch_add(count(reading.creatures_visited), Ordering::Relaxed);
        self.physics_moving
            .fetch_add(count(reading.physics_moving), Ordering::Relaxed);
        self.physics_mover_pairs
            .fetch_add(count(reading.physics_mover_pairs), Ordering::Relaxed);
        self.interest_allocations
            .fetch_add(count(reading.interest_allocations), Ordering::Relaxed);
        work.tick_updates += 7;
    }

    /// Adds one player projection: a fixed number of relaxed updates.
    pub fn record_projection(&self, reading: ProjectionReading, work: &mut DiagnosticsWork) {
        self.projections.fetch_add(1, Ordering::Relaxed);
        self.interest_candidates
            .fetch_add(count(reading.candidates_tested), Ordering::Relaxed);
        self.peak_relevant
            .fetch_max(count(reading.relevant), Ordering::Relaxed);
        self.entity_records
            .fetch_add(count(reading.entity_records), Ordering::Relaxed);
        self.projection_bytes
            .fetch_add(count(reading.payload_bytes), Ordering::Relaxed);
        work.projection_updates += 5;
    }

    /// Copies the counters and starts a new peak-density period. Off the hot path.
    pub fn read(&self) -> ZoneWorkTotals {
        let load = |value: &AtomicU64| value.load(Ordering::Relaxed);
        ZoneWorkTotals {
            ticks: load(&self.ticks),
            players: load(&self.players),
            creature_ai_evaluations: load(&self.creature_ai_evaluations),
            creatures_visited: load(&self.creatures_visited),
            physics_moving: load(&self.physics_moving),
            physics_mover_pairs: load(&self.physics_mover_pairs),
            interest_allocations: load(&self.interest_allocations),
            projections: load(&self.projections),
            interest_candidates: load(&self.interest_candidates),
            peak_relevant: self.peak_relevant.swap(0, Ordering::Relaxed),
            entity_records: load(&self.entity_records),
            projection_bytes: load(&self.projection_bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_costs_a_fixed_number_of_updates_and_peak_resets_on_read() {
        let zone = ZoneDiagnostics::default();
        let mut work = DiagnosticsWork::default();
        for players in [4, 400] {
            zone.record_tick(
                TickReading {
                    players,
                    creature_ai_evaluations: players * 3,
                    ..TickReading::default()
                },
                &mut work,
            );
        }
        for relevant in [12, 40, 7] {
            zone.record_projection(
                ProjectionReading {
                    relevant,
                    payload_bytes: 900,
                    ..ProjectionReading::default()
                },
                &mut work,
            );
        }
        assert_eq!(
            work,
            DiagnosticsWork {
                tick_updates: 14,
                projection_updates: 15
            }
        );
        let first = zone.read();
        assert_eq!((first.ticks, first.players), (2, 400));
        assert_eq!(first.creature_ai_evaluations, 1212);
        assert_eq!((first.projections, first.peak_relevant), (3, 40));
        assert_eq!(first.projection_bytes, 2700);
        assert_eq!(zone.read().peak_relevant, 0);
    }
}
