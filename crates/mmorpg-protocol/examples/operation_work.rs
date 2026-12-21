//! Deterministic work samples of the operations declared in
//! `.performance/contract.json` (#138), printed as the `operations` part of
//! `coding-tooling/work-evidence/v1`; `scripts/operation-work.py` adds the
//! envelope. Counters come from `mmorpg-core`; nothing here is timed. Every
//! projection is also checked against the exhaustive visibility oracle, so a
//! cheaper count can never come from a wrong answer. Publication counters (#1056) come from a
//! warm publication, checked byte for byte against a cold pack of the complete projection.
use std::error::Error;
use std::sync::Arc;

use mmorpg_core::{
    CanonicalPlayerCombat, CanonicalPlayerSnapshot, INTEREST_RADIUS_UNITS,
    PLAYER_HALF_EXTENTS_UNITS, ZoneDefinition, ZoneId, ZoneSimulation,
};
use mmorpg_protocol::{
    SheetEncodingCache, SnapshotDecoder, pack_projection_cached, pack_snapshot,
    pack_snapshot_acknowledged,
};
#[path = "../tests/support/visibility_oracle.rs"]
mod visibility_oracle;
use visibility_oracle::exhaustive_projection;

/// Interest cells are one interest radius wide.
const CELL: i32 = INTEREST_RADIUS_UNITS;
/// A quarter turn faces +X.
const EAST: u16 = 16_384;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn player(
    id: usize,
    position: [i32; 2],
    forward: i8,
    facing: u16,
) -> Result<CanonicalPlayerSnapshot> {
    Ok(CanonicalPlayerSnapshot {
        copper: 0,
        player_id: u32::try_from(id)? + 1,
        position: mmorpg_core::physics::from_units([
            position[0],
            PLAYER_HALF_EXTENTS_UNITS[1],
            position[1],
        ]),
        velocity: [0.0; 3],
        facing,
        forward,
        strafe: 0,
        jump_pending: false,
        rise: 0,
        breath: mmorpg_core::Breath::FULL,
        last_sequence: 0,
        spawn_slot: u16::try_from(id)?,
        inventory: mmorpg_core::Inventory::default(),
        inventory_revision: 1,
        equipment: mmorpg_core::Equipment::default(),
        combat: CanonicalPlayerCombat::default(),
        chat_ready_at: 0,
        chat: Vec::new(),
        quests: mmorpg_core::QuestLog::default(),
        waystones: mmorpg_core::WaystoneSet::EMPTY,
        discoveries: std::collections::BTreeSet::new(),
        mastery: mmorpg_core::WeaponMastery::default(),
        practice: Vec::new(),
        caches: std::collections::BTreeSet::new(),
        rares: std::collections::BTreeSet::new(),
        character: None,
        depths: mmorpg_core::DepthsRecord::default(),
        appearance: mmorpg_core::Appearance::DEFAULT,
        reset_cooldown: 0,
    })
}

/// A zone without content units holding `players`, in ID order.
fn zone(players: Vec<CanonicalPlayerSnapshot>) -> Result<ZoneSimulation> {
    let empty = ZoneSimulation::with_definition(ZoneId::new(1), ZoneDefinition::default())?;
    let mut canonical = empty.snapshot()?;
    canonical.players = players;
    Ok(ZoneSimulation::from_snapshot(
        canonical,
        Arc::clone(empty.content()),
    )?)
}

/// [`zone`] with every player a classed Warden, so each projected player has a body and a look
/// to list (#1371); the content binds the ability catalog classed players need. The unclassed
/// zone stays the visibility oracle's.
fn classed_zone(mut players: Vec<CanonicalPlayerSnapshot>) -> Result<ZoneSimulation> {
    for player in &mut players {
        player.combat.level = 1;
        player.combat.health = 1;
        player.combat.abilities.class = Some(mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Female,
        });
    }
    let bare = ZoneSimulation::with_definition(ZoneId::new(1), ZoneDefinition::default())?;
    let content = Arc::new(
        bare.content()
            .as_ref()
            .clone()
            .with_creature_abilities(Vec::new())?,
    );
    let empty = ZoneSimulation::with_content(ZoneId::new(1), content)?;
    let mut canonical = empty.snapshot()?;
    canonical.players = players;
    Ok(ZoneSimulation::from_snapshot(
        canonical,
        Arc::clone(empty.content()),
    )?)
}

/// Grid points at least three cells away from cell (0, 0), in a stable order.
fn far_points() -> Vec<[i32; 2]> {
    let mut points = Vec::new();
    for row in 0..51 {
        for column in 0..51 {
            let (x, z) = (column * 1_200 - 30_000, row * 1_200 - 30_000);
            let near = |v: i32| (-2 * CELL..3 * CELL).contains(&v);
            if !(near(x) && near(z)) {
                points.push([x, z]);
            }
        }
    }
    points
}

/// The projection of `viewer`, checked against the oracle: (tests, visible records).
fn project(zone: &ZoneSimulation, viewer: u32) -> Result<(usize, usize)> {
    let canonical = zone.snapshot()?;
    let observer = canonical
        .players
        .iter()
        .find(|p| p.player_id == viewer)
        .ok_or("the viewer is missing")?;
    let projection = zone.project_for_player(viewer)?;
    let packed = pack_snapshot(&projection.snapshot)?;
    if packed.payload != pack_snapshot(&exhaustive_projection(&canonical, observer))?.payload {
        return Err(format!("the projection for {viewer} differs from the oracle").into());
    }
    Ok((projection.stats.candidates_tested, packed.packed_entities))
}

/// Work of one warm publication to `viewers` (#1056): every viewer was published to on the
/// previous tick and acknowledged it, then the zone advanced one tick.
struct Publication {
    /// Entity records each viewer's projection built, in viewer order.
    records: Vec<usize>,
    /// Units each viewer's projection put in full priority order (#1871), in viewer order.
    ranked: Vec<usize>,
    /// Unit positions the round's projections read from the zone (#1877), summed.
    positions_read: usize,
    /// Looks each viewer's projection listed (#1371), in viewer order.
    looks: Vec<usize>,
    techniques_checked: Vec<usize>,
    zone_views_built: usize,
    sheets_built: usize,
}

/// Publishes to `viewers` cold, advances one tick and publishes warm, the way the zone host
/// does: each viewer's sheet stamps and encodings are held between ticks. Every packed
/// projection must equal a cold pack of the complete projection.
fn publish(zone: &mut ZoneSimulation, viewers: &[u32]) -> Result<Publication> {
    let mut caches: Vec<_> = viewers
        .iter()
        .map(|_| SheetEncodingCache::default())
        .collect();
    let mut decoders: Vec<_> = viewers.iter().map(|_| SnapshotDecoder::new()).collect();
    let mut run = |zone: &ZoneSimulation| -> Result<Publication> {
        let views = zone.zone_view_builds();
        // One round for every viewer, as the zone host keeps one until the zone changes (#1883).
        let mut round = mmorpg_core::PublicationRound::default();
        let mut publication = Publication {
            records: Vec::with_capacity(viewers.len()),
            ranked: Vec::with_capacity(viewers.len()),
            positions_read: 0,
            looks: Vec::with_capacity(viewers.len()),
            techniques_checked: Vec::with_capacity(viewers.len()),
            zone_views_built: 0,
            sheets_built: 0,
        };
        for (index, &viewer) in viewers.iter().enumerate() {
            let (cache, decoder) = (&mut caches[index], &mut decoders[index]);
            let acknowledged = decoder.revisions();
            let projection = zone.project_in_round(&mut round, viewer, &cache.held())?;
            let packed = pack_projection_cached(&projection, acknowledged, cache)?;
            let complete = zone.snapshot_for_player(viewer)?;
            if packed != pack_snapshot_acknowledged(&complete, acknowledged)? {
                return Err(
                    format!("the publication for {viewer} differs from a cold pack").into(),
                );
            }
            decoder.decode(&packed.payload)?;
            publication
                .records
                .push(projection.work.entity_records_built);
            publication.ranked.push(projection.work.units_ranked);
            publication.positions_read += projection.work.positions_read;
            publication
                .techniques_checked
                .push(projection.work.techniques_checked);
            publication.looks.push(projection.work.looks_listed);
            publication.sheets_built += projection.work.sheets_built;
        }
        publication.zone_views_built = usize::try_from(zone.zone_view_builds() - views)?;
        Ok(publication)
    };
    run(zone)?;
    zone.advance_tick()?;
    run(zone)
}

fn sample(dimensions: &[(&str, usize)], metrics: &[(&str, usize)]) -> String {
    let pairs = |values: &[(&str, usize)]| {
        values
            .iter()
            .map(|(name, value)| format!("\"{name}\":{value}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"dimensions\":{{{}}},\"metrics\":{{{}}}}}",
        pairs(dimensions),
        pairs(metrics)
    )
}

/// The viewer at a cell centre, `local` players around it and the rest far away.
fn project_one_viewer(population: usize, local: usize) -> Result<String> {
    let mut players = vec![player(0, [CELL / 2, CELL / 2], 0, 0)?];
    for index in 0..local {
        let offset = i32::try_from(index + 1)? * 100;
        players.push(player(players.len(), [CELL / 2 + offset, CELL / 2], 0, 0)?);
    }
    for point in far_points().into_iter().take(population - 1 - local) {
        players.push(player(players.len(), point, 0, 0)?);
    }
    let zone = zone(players.clone())?;
    let (tests, visible) = project(&zone, 1)?;
    let published = publish(&mut classed_zone(players)?, &[1])?;
    Ok(sample(
        &[("population", population), ("local", local)],
        &[
            ("exact_distance_tests", tests),
            ("visible_records", visible),
            ("entity_records_built", published.records[0]),
            ("zone_views_built", published.zone_views_built),
            ("sheets_built", published.sheets_built),
            ("looks_listed", published.looks[0]),
            ("techniques_checked", published.techniques_checked[0]),
        ],
    ))
}

/// Clusters of 21 players, each at the centre of a cell three cells from the next.
fn publish_sparse(recipients: usize) -> Result<String> {
    let mut players = Vec::new();
    'clusters: for kz in -2..=2 {
        for kx in -2..=2 {
            for index in 0..21 {
                if players.len() == recipients {
                    break 'clusters;
                }
                let spread = index * 40;
                let at = [kx * 3 * CELL + CELL / 2 + spread, kz * 3 * CELL + CELL / 2];
                players.push(player(players.len(), at, 0, 0)?);
            }
        }
    }
    let mut zone = zone(players)?;
    let mut tests = 0;
    for viewer in 1..=u32::try_from(recipients)? {
        tests += project(&zone, viewer)?.0;
    }
    let viewers: Vec<u32> = (1..=u32::try_from(recipients)?).collect();
    let published = publish(&mut zone, &viewers)?;
    Ok(sample(
        &[("recipients", recipients)],
        &[
            ("exact_distance_tests", tests),
            ("entity_records_built", published.records.iter().sum()),
            ("zone_views_built", published.zone_views_built),
            ("sheets_built", published.sheets_built),
        ],
    ))
}

/// Everyone inside one interest radius.
fn publish_dense_hub(recipients: usize) -> Result<String> {
    let players = (0..recipients)
        .map(|index| {
            let value = i32::try_from(index)?;
            player(
                index,
                [(value % 16) * 64 + CELL / 4, (value / 16) * 64 + CELL / 4],
                0,
                0,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let mut zone = zone(players)?;
    let (mut largest, mut visible) = (0, 0);
    for viewer in 1..=u32::try_from(recipients)? {
        let (tests, records) = project(&zone, viewer)?;
        largest = largest.max(tests);
        visible = visible.max(records);
    }
    let viewers: Vec<u32> = (1..=u32::try_from(recipients)?).collect();
    let published = publish(&mut zone, &viewers)?;
    Ok(sample(
        &[("recipients", recipients)],
        &[
            ("largest_recipient_tests", largest),
            ("visible_records_per_recipient", visible),
            (
                "largest_recipient_records",
                published.records.iter().copied().max().unwrap_or(0),
            ),
            (
                "largest_recipient_ranked",
                published.ranked.iter().copied().max().unwrap_or(0),
            ),
            ("round_positions_read", published.positions_read),
            ("round_records_built", published.records.iter().sum()),
            ("zone_views_built", published.zone_views_built),
            ("sheets_built", published.sheets_built),
        ],
    ))
}

/// Stationary players far apart plus `moved` players running east across a cell boundary.
fn tick_maintenance(population: usize, moved: usize) -> Result<String> {
    let mut players = Vec::new();
    for point in far_points().into_iter().take(population) {
        players.push(player(players.len(), point, 0, 0)?);
    }
    for index in 0..moved {
        let row = i32::try_from(index)? * 300;
        players.push(player(
            players.len(),
            [CELL - 5, CELL / 2 + row - 4_000],
            1,
            EAST,
        )?);
    }
    let mut zone = zone(players)?;
    let before = zone.interest_maintenance_stats();
    zone.advance_tick()?;
    let after = zone.interest_maintenance_stats();
    let writes = (after.bucket_inserts - before.bucket_inserts)
        + (after.bucket_removes - before.bucket_removes)
        + (after.bucket_moves - before.bucket_moves);
    if after.bucket_moves - before.bucket_moves != moved {
        return Err("every runner must cross exactly one cell boundary".into());
    }
    Ok(sample(
        &[("population", population), ("moved", moved)],
        &[
            (
                "full_index_rebuilds",
                after.full_rebuilds - before.full_rebuilds,
            ),
            ("bucket_writes", writes),
            (
                "units_inspected",
                after.units_inspected - before.units_inspected,
            ),
        ],
    ))
}

/// Indexed area lookups (#1063) on a `side` × `side` grid over Greyhaven's playable bounds:
/// the most polygon edges one lookup tests stays fixed however densely the zone is sampled.
fn area_lookup(side: usize) -> Result<String> {
    let bounds = mmorpg_greyhaven::greyhaven_vale::PLAYABLE_BOUNDS;
    let areas = mmorpg_greyhaven::greyhaven_vale::areas();
    let steps = i32::try_from(side)?;
    let mut largest = 0;
    for row in 0..steps {
        for column in 0..steps {
            let x = bounds.min[0] + (bounds.max[0] - bounds.min[0]) * column / steps + 7;
            let z = bounds.min[1] + (bounds.max[1] - bounds.min[1]) * row / steps + 7;
            largest = largest.max(areas.area_at_counted(x, z).1);
        }
    }
    Ok(sample(
        &[("samples", side * side)],
        &[("largest_lookup_edge_tests", largest)],
    ))
}

/// The tick grant bound of the deferred-drain samples.
const DRAIN_TICK_GRANTS: u16 = 16;

/// One tick over a deferred reward backlog of `backlog` raid payouts spread over 64 players
/// (#1112): the drain visits what the tick's grant bound pays, never the whole backlog.
fn deferred_reward_drain(backlog: usize) -> Result<String> {
    const PLAYERS: usize = 64;
    let points = far_points();
    let players = (0..PLAYERS)
        .map(|index| player(index, points[index], 0, 0))
        .collect::<Result<Vec<_>>>()?;
    let base = zone(players)?;
    let mut canonical = base.snapshot()?;
    let mut history = mmorpg_core::RewardHistory::new(65_536, DRAIN_TICK_GRANTS)?;
    for entry in 0..backlog {
        history.defer(
            0,
            u32::try_from(entry % PLAYERS)? + 1,
            mmorpg_core::RewardKey::RaidParticipation {
                incident: u32::try_from(entry / PLAYERS)? + 1,
            },
            mmorpg_core::RewardPayout {
                experience: 120,
                copper: 15,
            },
        );
    }
    canonical.rewards = Some(history);
    let mut zone = ZoneSimulation::from_snapshot(canonical, Arc::clone(base.content()))?;
    zone.advance_tick()?;
    let paid = zone.reward_history().ok_or("reward tracking")?.grants.len();
    if paid != usize::from(DRAIN_TICK_GRANTS).min(backlog) {
        return Err("the drain must fill the tick's grant bound".into());
    }
    Ok(sample(
        &[("backlog", backlog)],
        &[
            (
                "deferred_rewards_visited",
                zone.tick_work().deferred_rewards_visited,
            ),
            ("deferred_rewards_paid", paid),
        ],
    ))
}

/// The tick that ends a cart day for `players` players, each holding `held` content receipts
/// and one receipt of the ending day (#1128): the expiry visits each player once and each
/// expired receipt once, never the content receipts.
fn incident_receipt_expiry(players: usize, held: usize) -> Result<String> {
    let points = far_points();
    let roster = (0..players)
        .map(|index| player(index, points[index], 0, 0))
        .collect::<Result<Vec<_>>>()?;
    let base = zone(roster)?;
    let mut canonical = base.snapshot()?;
    // The tick after the next one starts a new day, so the next tick raises the cart floor.
    canonical.tick = u64::from(mmorpg_core::DAY_TICKS - mmorpg_core::ZONE_START_TIME) - 2;
    let probe = ZoneSimulation::from_snapshot(canonical.clone(), Arc::clone(base.content()))?;
    let ending = probe.incident_floors().cart;
    let mut history = mmorpg_core::RewardHistory::new(1 << 20, 16)?;
    for id in 1..=u32::try_from(players)? {
        let mut keys: std::collections::BTreeSet<_> = (1..=u32::try_from(held)?)
            .map(|cache| mmorpg_core::RewardKey::Cache { cache })
            .collect();
        keys.insert(mmorpg_core::RewardKey::CartDefence { incident: ending });
        history.players.insert(id, keys);
    }
    canonical.rewards = Some(history);
    let mut zone = ZoneSimulation::from_snapshot(canonical, Arc::clone(base.content()))?;
    zone.advance_tick()?;
    let history = zone.reward_history().ok_or("reward tracking")?;
    if zone.incident_floors().cart <= ending || history.known_count() != players * held {
        return Err("the day's receipts must expire and every content receipt stay".into());
    }
    Ok(sample(
        &[("players", players), ("held", held)],
        &[(
            "incident_receipts_visited",
            zone.tick_work().incident_receipts_visited,
        )],
    ))
}

fn main() -> Result<()> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let operations = [
        (
            "project-one-viewer",
            [(128, 8), (256, 8), (512, 8), (512, 4), (512, 16)]
                .into_iter()
                .map(|(population, local)| project_one_viewer(population, local))
                .collect::<Result<Vec<_>>>()?,
        ),
        (
            "publish-sparse",
            [126, 252, 504]
                .into_iter()
                .map(publish_sparse)
                .collect::<Result<Vec<_>>>()?,
        ),
        (
            "publish-dense-hub",
            [64, 128, 256]
                .into_iter()
                .map(publish_dense_hub)
                .collect::<Result<Vec<_>>>()?,
        ),
        (
            "tick-maintenance",
            [(128, 8), (256, 8), (448, 8), (448, 16), (448, 32)]
                .into_iter()
                .map(|(population, moved)| tick_maintenance(population, moved))
                .collect::<Result<Vec<_>>>()?,
        ),
        (
            "area-lookup",
            [32, 64, 128]
                .into_iter()
                .map(area_lookup)
                .collect::<Result<Vec<_>>>()?,
        ),
        (
            "deferred-reward-drain",
            [64, 256, 1_024]
                .into_iter()
                .map(deferred_reward_drain)
                .collect::<Result<Vec<_>>>()?,
        ),
        (
            "incident-receipt-expiry",
            [(64, 64), (256, 64), (512, 64), (512, 16), (512, 128)]
                .into_iter()
                .map(|(players, held)| incident_receipt_expiry(players, held))
                .collect::<Result<Vec<_>>>()?,
        ),
    ];
    let operations = operations
        .iter()
        .map(|(id, samples)| format!("{{\"id\":\"{id}\",\"samples\":[{}]}}", samples.join(",")))
        .collect::<Vec<_>>()
        .join(",");
    println!("{{\"operations\":[{operations}]}}");
    Ok(())
}
