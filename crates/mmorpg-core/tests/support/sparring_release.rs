//! The `sparring-release` workload (#1584, `.performance/contract.json`): in Greyhaven, `recruits`
//! warriors in Soldier's Discipline's courtyard lesson spar with the sparring partner, each on its
//! threat table, while `idle` players stand in the Outpost. Each measured tick counts the release
//! step's partner lookups and the threat entries it checked for a recruit out of the lesson.
//! Shared by `mmorpg-core`'s `sparring_release` test and `sparring_release_work` example. Counters
//! only; nothing is timed.
#![allow(dead_code)]

use std::error::Error;
use std::sync::Arc;

use mmorpg_core::apprenticeship::{SOLDIERS_DISCIPLINE, SPARRING_PARTNER, YARD_MASTER};
use mmorpg_core::{
    CanonicalZoneSnapshot, CreatureAi, EntityRef, NpcId, ThreatEntry, ZoneCommand, ZoneContent,
    ZoneSimulation,
};
use mmorpg_greyhaven::{GREYHAVEN_ZONE, greyhaven_vale};

/// Warm ticks before the measurement.
pub const WARM_UP_TICKS: usize = 4;
/// Measured ticks; each metric is the largest of them.
pub const MEASURED_TICKS: usize = 16;
/// `(recruits, idle)`, as in `.performance/contract.json`.
pub const SCALE_POINTS: [(usize, usize); 5] = [(1, 16), (2, 16), (4, 16), (2, 64), (2, 160)];
/// Where the recruits spar, inside the partner's exercise ground.
const COURTYARD: [i32; 2] = [-530, 1_040];

/// The largest per-tick work of the measured ticks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SparringReleaseRun {
    pub sparring_lookups: usize,
    pub sparring_threat_scanned: usize,
    /// Recruits still on the partner's threat table after the last measured tick.
    pub sparring: usize,
}

fn change(
    zone: ZoneSimulation,
    f: impl FnOnce(&mut CanonicalZoneSnapshot),
) -> Result<ZoneSimulation, Box<dyn Error>> {
    let content = Arc::clone(zone.content());
    let mut state = zone.snapshot()?;
    f(&mut state);
    Ok(ZoneSimulation::from_snapshot(state, content)?)
}

/// Stands the recruits `1..=recruits` in a row at `[x, z]`.
fn stand(
    zone: ZoneSimulation,
    recruits: u32,
    [x, z]: [i32; 2],
) -> Result<ZoneSimulation, Box<dyn Error>> {
    let content: Arc<ZoneContent> = Arc::clone(zone.content());
    let mut zone = change(zone, |state| {
        for player in &mut state.players {
            let id = player.player_id;
            if (1..=recruits).contains(&id) {
                let z = z + 80 * i32::try_from(id).unwrap_or(0);
                let y = content.definition().ground_at(x, z) + 90;
                player.position = mmorpg_core::physics::from_units([x, y, z]);
                player.velocity = [0.0; 3];
            }
        }
    })?;
    zone.advance_tick()?;
    Ok(zone)
}

/// Every recruit sends `command` and the zone advances a tick; refusals fail the workload.
fn send(
    zone: &mut ZoneSimulation,
    recruits: u32,
    sequence: &mut u32,
    command: ZoneCommand,
) -> Result<(), Box<dyn Error>> {
    *sequence += 1;
    for player in 1..=recruits {
        zone.apply_command(player, *sequence, command)?;
    }
    zone.advance_tick()?;
    for player in 1..=recruits {
        let events = zone.snapshot_for_player(player)?.events;
        if let Some(error) = events
            .iter()
            .find(|event| matches!(event, mmorpg_core::ZoneEvent::Error { .. }))
        {
            return Err(format!("recruit {player}: {command:?} refused: {error:?}").into());
        }
    }
    Ok(())
}

/// Every recruit walks up beside `npc` with its weapon sheathed.
fn beside(
    zone: ZoneSimulation,
    recruits: u32,
    sequence: &mut u32,
    npc: NpcId,
) -> Result<ZoneSimulation, Box<dyn Error>> {
    let [x, z] = zone.npc_placement(npc).ok_or("the NPC stands")?.position;
    let mut zone = stand(zone, recruits, [x - 110, z - 160])?;
    send(
        &mut zone,
        recruits,
        sequence,
        ZoneCommand::SetWeaponDrawn(false),
    )?;
    Ok(zone)
}

/// The zone of the workload, warmed up: recruits `1..=recruits` sparring with the partner in the
/// courtyard and players after them idle in the Outpost.
pub fn warm_zone(recruits: usize, idle: usize) -> Result<ZoneSimulation, Box<dyn Error>> {
    let content = greyhaven_vale::content();
    let giver = content
        .quest(SOLDIERS_DISCIPLINE)
        .ok_or("Greyhaven has Soldier's Discipline")?
        .giver;
    let mut zone = ZoneSimulation::with_content(GREYHAVEN_ZONE, content)?;
    let recruits = u32::try_from(recruits)?;
    for player in 1..=recruits + u32::try_from(idle)? {
        zone.add_player(player)?;
    }
    zone.advance_tick()?;
    let mut sequence = 0;
    send(
        &mut zone,
        recruits,
        &mut sequence,
        ZoneCommand::ChooseClass { class: 0, sex: 0 },
    )?;
    let mut zone = beside(zone, recruits, &mut sequence, giver)?;
    send(
        &mut zone,
        recruits,
        &mut sequence,
        ZoneCommand::AcceptQuest {
            npc: giver,
            quest: SOLDIERS_DISCIPLINE.get(),
        },
    )?;
    let mut zone = beside(zone, recruits, &mut sequence, YARD_MASTER)?;
    send(
        &mut zone,
        recruits,
        &mut sequence,
        ZoneCommand::QuestAction { npc: YARD_MASTER },
    )?;
    let zone = stand(zone, recruits, COURTYARD)?;
    // Each recruit has struck the partner once.
    let mut zone = change(zone, |state| {
        if let Some(partner) = state
            .creatures
            .iter_mut()
            .find(|creature| creature.creature_id == SPARRING_PARTNER)
        {
            partner.ai = CreatureAi::Engaged;
            partner.threat = (1..=recruits)
                .map(|player| ThreatEntry {
                    entity: EntityRef::Player(player),
                    threat: 10,
                })
                .collect();
        }
    })?;
    for _ in 0..WARM_UP_TICKS {
        zone.advance_tick()?;
    }
    Ok(zone)
}

/// Measures [`MEASURED_TICKS`] warm ticks of the workload.
pub fn measure(recruits: usize, idle: usize) -> Result<SparringReleaseRun, Box<dyn Error>> {
    let mut zone = warm_zone(recruits, idle)?;
    let mut run = SparringReleaseRun::default();
    for _ in 0..MEASURED_TICKS {
        zone.advance_tick()?;
        let work = zone.tick_work();
        run.sparring_lookups = run.sparring_lookups.max(work.sparring_lookups);
        run.sparring_threat_scanned = run
            .sparring_threat_scanned
            .max(work.sparring_threat_scanned);
    }
    run.sparring = zone
        .snapshot()?
        .creatures
        .iter()
        .find(|creature| creature.creature_id == SPARRING_PARTNER)
        .map_or(0, |partner| partner.threat.len());
    Ok(run)
}

/// One `sparring-release` sample in the work-evidence shape.
pub fn sample(recruits: usize, idle: usize) -> Result<String, Box<dyn Error>> {
    let run = measure(recruits, idle)?;
    Ok(format!(
        "{{\"dimensions\":{{\"recruits\":{recruits},\"idle\":{idle}}},\"metrics\":{{\"sparring_lookups\":{},\"sparring_threat_scanned\":{}}}}}",
        run.sparring_lookups, run.sparring_threat_scanned
    ))
}
