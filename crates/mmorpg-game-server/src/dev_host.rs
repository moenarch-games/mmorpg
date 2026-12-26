//! Development character admission composed with the shared graceful-recovery host.
use crate::party::{PartyChannel, PartyControl, PartyService, PartyZone};
use crate::{DevCharacterService, DevCharacterStorage, ZoneGameServerAdapter, zone_match_id};
use game_server::{
    LiveMatchHost, MatchHostRecoveryConfig, MatchHostServer, MatchHostStatusConfig,
    MatchHostWebTransportConfig, MatchId, PreparedLiveMatchHost, RecoveryImage, ReplayRecord,
    prepare_live_match_host_for_recovery,
};
use mmorpg_characters::EntryBackend;
use mmorpg_control_plane::party::PartyAuthority;
use mmorpg_core::ZoneId;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;

type HostResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// A spawned task that stops when serving returns, whichever way it does.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct DevelopmentCharacterHostConfig {
    pub directory: PathBuf,
    pub recovery_directory: Option<PathBuf>,
    pub zone_ids: Vec<ZoneId>,
    pub reconnect_grace_ticks: u64,
}

async fn prepare(
    ids: Vec<MatchId>,
    ownership: Option<Arc<File>>,
    party_channels: BTreeMap<MatchId, PartyChannel>,
    directory: PathBuf,
    grace: u64,
    world_seed: u64,
    ended: crate::baselines::Ended,
) -> HostResult<PreparedLiveMatchHost<ZoneGameServerAdapter>> {
    let expected: BTreeSet<_> = ids.iter().cloned().collect();
    if ids.is_empty() || expected.len() != ids.len() {
        return Err("development host needs a nonempty, unique zone set".into());
    }
    let prepared = prepare_live_match_host_for_recovery(
        ids,
        move |id: &MatchId| -> Result<_, String> {
            let zone = crate::match_zone(id)?;
            let mut adapter = ZoneGameServerAdapter::with_world_seed(
                zone,
                mmorpg_greyhaven::content_for_zone(zone),
                world_seed,
            )
            .map_err(|error| error.to_string())?;
            match &ownership {
                Some(ownership) => adapter.require_character_claims(Arc::clone(ownership)),
                None => adapter.require_durable_character_claims(),
            }
            if let Some(channel) = party_channels.get(id) {
                adapter.attach_parties(channel.clone());
            }
            adapter.end_sessions_on_recovery(&crate::baselines::ended_in(&ended, id));
            Ok(adapter)
        },
        expected.len(),
        grace,
        MatchHostRecoveryConfig { directory },
    )
    .await?;
    let actual: BTreeSet<_> = prepared
        .host()
        .statuses()
        .await
        .into_iter()
        .map(|status| status.id)
        .collect();
    if actual != expected {
        return Err("recovery zone set differs from configured zones".into());
    }
    Ok(prepared)
}

async fn snapshots(
    host: &LiveMatchHost<ZoneGameServerAdapter>,
) -> HostResult<Vec<(MatchId, Vec<u8>)>> {
    let mut snapshots = Vec::new();
    for status in host.statuses().await {
        let snapshot = host
            .inspect(&status.id, |runtime| runtime.snapshot())
            .await??;
        snapshots.push((status.id, snapshot.payload));
    }
    Ok(snapshots)
}

/// Explicit development/LAN trust mode. Persistent characters use the existing
/// whole-host graceful recovery so final commits read the exact stopped checkpoint.
pub async fn serve_development_character_host(
    config: DevelopmentCharacterHostConfig,
    transport: MatchHostWebTransportConfig,
    status: MatchHostStatusConfig,
    shutdown: mpsc::Receiver<()>,
) -> HostResult<()> {
    let directory = config.directory;
    let recovery = config
        .recovery_directory
        .unwrap_or_else(|| directory.join("zone-recovery"));
    let storage =
        tokio::task::spawn_blocking(move || DevCharacterStorage::open(&directory)).await??;
    let ids: Vec<_> = config
        .zone_ids
        .into_iter()
        .map(zone_match_id)
        .collect::<Result<_, _>>()?;
    serve_characters_managed(
        storage,
        ids,
        recovery,
        config.reconnect_grace_ticks,
        transport,
        status,
        shutdown,
        None,
    )
    .await
}

/// Managed native hosting retains the existing persistence and party composition.
pub async fn serve_managed_character_host(
    config: DevelopmentCharacterHostConfig,
    transport: MatchHostWebTransportConfig,
    status: MatchHostStatusConfig,
    shutdown: mpsc::Receiver<()>,
    managed: crate::hosted_access::ManagedWorld,
) -> HostResult<()> {
    let directory = config.directory;
    let recovery = config
        .recovery_directory
        .unwrap_or_else(|| directory.join("zone-recovery"));
    let storage =
        tokio::task::spawn_blocking(move || DevCharacterStorage::open(&directory)).await??;
    let ids = config
        .zone_ids
        .into_iter()
        .map(zone_match_id)
        .collect::<Result<Vec<_>, _>>()?;
    serve_characters_managed(
        storage,
        ids,
        recovery,
        config.reconnect_grace_ticks,
        transport,
        status,
        shutdown,
        Some(managed),
    )
    .await
}

/// Serves `ids` with character claims against `storage`.
#[allow(clippy::too_many_arguments)]
async fn serve_characters_managed<B: EntryBackend + Send + Sync + 'static>(
    mut storage: DevCharacterStorage<B>,
    ids: Vec<MatchId>,
    recovery: PathBuf,
    grace: u64,
    transport: MatchHostWebTransportConfig,
    status: MatchHostStatusConfig,
    shutdown: mpsc::Receiver<()>,
    managed: Option<crate::hosted_access::ManagedWorld>,
) -> HostResult<()> {
    let ownership = storage.ownership();
    let party_channels: BTreeMap<MatchId, PartyChannel> = ids
        .iter()
        .map(|id| (id.clone(), PartyChannel::default()))
        .collect();
    // A saved world that fails to load (no seed, a revision this build cannot replay, a
    // corrupt bundle) is reported as unrecoverable, so Host World can offer to archive it
    // rather than retry it forever (#1600). It is never reset here.
    let saved = crate::baselines::saved(&recovery)?;
    let unrecoverable = |error: Box<dyn Error + Send + Sync>| -> Box<dyn Error + Send + Sync> {
        if saved {
            Box::new(crate::local_world::UnrecoverableWorld(error.to_string()))
        } else {
            error
        }
    };
    // The next start continues from the newest baseline and the inputs accepted after it
    // (ADR 0026). Only a save older than baselines still replays from genesis, once, and
    // needs the secret seed (#1111) kept beside it.
    let world_seed = {
        let recovery = recovery.clone();
        tokio::task::spawn_blocking(move || crate::world_seed::for_recovery(&recovery))
            .await?
            .map_err(|error| unrecoverable(error.into()))?
    };
    let restored =
        crate::baselines::restore(&recovery, &ids, &|id| storage.committed(id), |ended| {
            prepare(
                ids.clone(),
                ownership.clone(),
                party_channels.clone(),
                recovery.clone(),
                grace,
                world_seed,
                ended,
            )
        })
        .await
        .map_err(|error| match error {
            error @ crate::baselines::RestoreError::Load(_) => unrecoverable(Box::new(error)),
            error @ crate::baselines::RestoreError::Store(_) => Box::new(error),
        })?;
    let crate::baselines::Restored {
        prepared,
        baselines,
        ended,
    } = restored;
    let host = prepared.host();
    let party_authority: Box<dyn PartyAuthority + Send> =
        Box::new(mmorpg_control_plane::party::LocalParties::new());
    let mut party_zones = BTreeMap::new();
    for (id, channel) in party_channels {
        let zone = crate::match_zone(&id)?;
        party_zones.insert(
            id.clone(),
            PartyZone {
                zone,
                lease: None,
                channel,
            },
        );
    }
    let parties = PartyService::new(host.clone(), party_authority, party_zones);
    tokio::spawn(Arc::clone(&parties).run());
    let restored = snapshots(&host).await?;
    storage = tokio::task::spawn_blocking(move || {
        for (id, payload) in restored {
            storage.restore_snapshot(&id, &payload, &ended)?;
        }
        Ok::<_, String>(storage)
    })
    .await??;
    let service =
        DevCharacterService::with_shared_storage(host.clone(), Arc::new(Mutex::new(storage)))
            .with_baselines(baselines);
    let control = Arc::new(crate::hosted_access::ScopedControl::new(
        PartyControl {
            inner: service.clone(),
            parties,
        },
        managed.clone(),
    ));
    let sharing = async {
        match managed {
            Some(managed) => managed.run(host.clone(), control.clone()).await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(sharing);
    // A storage failure that must stop the host stops it like a shutdown request,
    // so the drain below still commits the final snapshots and returns the leases.
    let (stop, stopping) = mpsc::channel(4);
    let _forward = {
        let stop = stop.clone();
        let mut shutdown = shutdown;
        AbortOnDrop(tokio::spawn(async move {
            while shutdown.recv().await.is_some() {
                if stop.send(()).await.is_err() {
                    break;
                }
            }
        }))
    };
    let serving = MatchHostServer::new(prepared, transport)
        .control((*control).clone())
        .status(status)
        .shutdown(stopping)
        .serve();
    tokio::pin!(serving);
    let mut interval = tokio::time::interval(crate::baselines::INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut stopped_by: Option<String> = None;
    loop {
        tokio::select! {
            result = &mut serving => { result?; break; }
            _ = &mut sharing => return Err("Hosted sharing worker ended".into()),
            _ = interval.tick(), if stopped_by.is_none() => {
                if !host.is_serving() { continue; }
                let service = service.clone();
                // A character that fails to save fails alone (#1145). Only losing a
                // zone to a newer host stops this one: no save pass runs after it,
                // and serving drains through the normal shutdown below.
                let saved = tokio::task::spawn_blocking(move || service.save_all())
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|saved| saved);
                match saved {
                    Ok(report) => log_save_report(&report),
                    Err(error) => {
                        eprintln!("character storage failed, stopping the host: {error}");
                        stopped_by = Some(error);
                        let _ = stop.send(()).await;
                    }
                }
            }
        }
    }
    // The provider has frozen every writer and atomically saved the exact final image.
    // Its typed final checkpoint is already the canonical state we need, so nothing is
    // replayed here. Leave the bundle untouched: the next start's verification still owns
    // restoration, while final character commits use this same frozen state.
    let final_snapshots =
        tokio::task::spawn_blocking(move || stopped_snapshots(&recovery, &ids)).await??;
    let finished =
        tokio::task::spawn_blocking(move || service.finish_snapshots(final_snapshots)).await?;
    if let Some(error) = stopped_by {
        if let Err(finish) = finished {
            eprintln!("{finish}");
        }
        return Err(format!("character storage stopped the host: {error}").into());
    }
    finished?;
    Ok(())
}

/// Logs a character's failed saves when they start, when its session is
/// logged out, and every minute while they last, not every pass.
fn log_save_report(report: &crate::dev_characters::SaveReport) {
    for failure in &report.failed {
        if failure.consecutive == 1 || failure.log_out || failure.consecutive % 60 == 0 {
            eprintln!(
                "{} player {}: save failed ({} in a row){}: {}",
                failure.zone,
                failure.player,
                failure.consecutive,
                if failure.log_out { ", logged out" } else { "" },
                failure.error
            );
        }
    }
    for (zone, error) in &report.unread {
        eprintln!("{zone}: characters not saved this pass: {error}");
    }
}

/// Read only our just-written, stopped recovery bundle through its owner's typed codec.
/// Each checkpoint's whole zone is restored and checked here once; the final character
/// commit then reads only its records.
fn stopped_snapshots(directory: &Path, ids: &[MatchId]) -> HostResult<Vec<(MatchId, Vec<u8>)>> {
    ids.iter()
        .map(|id| {
            let image =
                RecoveryImage::read_file(&directory.join(format!("{}.recovery", id.as_str())))?;
            let Some(ReplayRecord::Checkpoint { snapshot }) = image.replay.records().last() else {
                return Err(
                    format!("Stopped recovery for {id} has no final canonical checkpoint").into(),
                );
            };
            if snapshot.tick != image.current_tick
                || snapshot.state_hash
                    != game_server::snapshot_hash(snapshot.tick, &snapshot.payload)
            {
                return Err(format!(
                    "Stopped recovery for {id} has an inconsistent final checkpoint"
                )
                .into());
            }
            let expected = crate::match_zone(id)?;
            let (zone, _) = ZoneGameServerAdapter::decode_stored_zone(
                &snapshot.payload,
                mmorpg_greyhaven::content_for_zone(expected),
            )?;
            if zone.zone_id() != expected || zone.current_tick() != image.current_tick {
                return Err(format!(
                    "Stopped recovery checkpoint does not match {id} and its final tick"
                )
                .into());
            }
            Ok((id.clone(), snapshot.payload.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn final_character_snapshot_is_the_exact_last_stopped_checkpoint() {
        let directory = tempfile::tempdir().unwrap();
        let id = zone_match_id(ZoneId::new(1)).unwrap();
        let mut runtime = game_server::MatchRuntime::new_with_replay_capture(
            ZoneGameServerAdapter::with_content(
                ZoneId::new(1),
                mmorpg_greyhaven::content_for_zone(ZoneId::new(1)),
            )
            .unwrap(),
            120,
        );
        for _ in 0..4 {
            runtime.advance_tick().unwrap();
        }
        runtime.freeze_for_recovery();
        let final_snapshot = runtime.snapshot().unwrap();
        runtime
            .recovery_image()
            .unwrap()
            .write_atomic(&directory.path().join("zone-1.recovery"))
            .unwrap();
        assert_eq!(
            stopped_snapshots(directory.path(), std::slice::from_ref(&id)).unwrap(),
            vec![(id, final_snapshot.payload)]
        );
        // The codec/file association must not permit another match's final commit.
        std::fs::copy(
            directory.path().join("zone-1.recovery"),
            directory.path().join("zone-2.recovery"),
        )
        .unwrap();
        assert!(
            stopped_snapshots(directory.path(), &[zone_match_id(ZoneId::new(2)).unwrap()]).is_err()
        );
        // Reading final character state never consumes next startup's recovery bundle.
        assert!(RecoveryImage::read_file(&directory.path().join("zone-1.recovery")).is_ok());
    }
}
