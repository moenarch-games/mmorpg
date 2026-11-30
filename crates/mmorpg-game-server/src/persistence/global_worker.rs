//! One owned global-backend worker: grant renewal remains independent of zone
//! ticks and checkpoint uploads. Only a stopped/joined host may request retirement.
use super::{
    backend::{BackendConfig, ConfirmedZoneGrant, GlobalBackend, OwnGrant},
    postgres::StreamFence,
};
use mmorpg_control_plane::{HostId, LocalZonePermit, ZoneLease};
use mmorpg_core::ZoneId;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use tokio::sync::{oneshot, watch};

pub(crate) struct ZoneGrant {
    pub fence: StreamFence,
    pub permit: Arc<LocalZonePermit>,
}
enum Stop {
    Retire,
    Abandon,
}
enum Cancel {
    Query,
    Stop,
}
pub(crate) struct BackendWorker {
    stop: mpsc::SyncSender<Stop>,
    cancellation: mpsc::SyncSender<Cancel>,
    cancelled: Arc<AtomicBool>,
    permits: Arc<Mutex<Vec<Arc<LocalZonePermit>>>>,
    thread: Option<thread::JoinHandle<Result<(), String>>>,
    pub faults: watch::Receiver<Option<String>>,
}
impl BackendWorker {
    pub(crate) async fn start(
        config: BackendConfig,
        zones: Vec<ZoneId>,
        host: HostId,
        ttl: Duration,
        renew_every: Duration,
        own_grant: OwnGrant,
    ) -> Result<(Self, Vec<ZoneGrant>), String> {
        if renew_every.is_zero() || renew_every >= ttl {
            return Err("renewal interval must be positive and shorter than grant lifetime".into());
        }
        let (stop, requests) = mpsc::sync_channel(1);
        let (cancellation, cancellations) = mpsc::sync_channel(1);
        let (faults_tx, faults) = watch::channel(None);
        let (ready, response) = oneshot::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let permits = Arc::new(Mutex::new(Vec::new()));
        let worker_flag = Arc::clone(&cancelled);
        let worker_permits = Arc::clone(&permits);
        let cancellation_end = cancellation.clone();
        let thread = thread::Builder::new()
            .name("mmorpg-global-backend".into())
            .spawn(move || {
                let mut backend = match GlobalBackend::connect(config) {
                    Ok(backend) => backend,
                    Err(cause) => {
                        let cause = cause.to_string();
                        let _ = ready.send(Err(cause.clone()));
                        return Err(cause);
                    }
                };
                backend.set_cancellation(Arc::clone(&worker_flag));
                let tokens = backend.cancellers();
                let canceller = thread::Builder::new()
                    .name("mmorpg-global-cancel".into())
                    .spawn(move || {
                        while let Ok(command) = cancellations.recv() {
                            match command {
                                Cancel::Query => {
                                    for token in &tokens {
                                        let _ = token.cancel();
                                    }
                                }
                                Cancel::Stop => break,
                            }
                        }
                    })
                    .map_err(|cause| cause.to_string())?;
                let mut active = Vec::<ConfirmedZoneGrant>::new();
                let initialized = (|| -> Result<Vec<ZoneGrant>, String> {
                    let mut result = Vec::new();
                    for zone in zones {
                        if worker_flag.load(Ordering::Acquire) {
                            return Err("global backend startup cancelled".into());
                        }
                        let stored = backend
                            .assignment(zone)
                            .map_err(|cause| cause.to_string())?;
                        if let (Some(stored), OwnGrant::TakeBack { confirmed_stopped }) =
                            (&stored, own_grant)
                            && !stored.retired
                            && stored.lease.host_id == host
                        {
                            take_back(&mut backend, &stored.lease, ttl, confirmed_stopped)?;
                        }
                        let previous = stored.map_or(0, |stored| stored.lease.epoch);
                        let grant = backend
                            .grant(zone, host.clone(), previous, ttl)
                            .map_err(|cause| cause.to_string())?;
                        let permit = grant.permit();
                        worker_permits
                            .lock()
                            .map_err(|cause| cause.to_string())?
                            .push(Arc::clone(&permit));
                        result.push(ZoneGrant {
                            fence: grant.fence().clone(),
                            permit,
                        });
                        active.push(grant);
                    }
                    Ok(result)
                })();
                let mut failed = false;
                let outcome = match initialized {
                    Err(cause) => {
                        for grant in &active {
                            let _ = backend.retire_after_stop(grant);
                        }
                        let _ = ready.send(Err(cause.clone()));
                        Err(cause)
                    }
                    Ok(grants) => {
                        if ready.send(Ok(grants)).is_err() {
                            for grant in &active {
                                let _ = backend.retire_after_stop(grant);
                            }
                            Err("global backend startup abandoned".into())
                        } else {
                            loop {
                                match requests.recv_timeout(renew_every) {
                                    Ok(Stop::Retire) => {
                                        let mut result = Ok(());
                                        for grant in &active {
                                            if let Err(cause) = backend.retire_after_stop(grant) {
                                                result = Err(cause.to_string());
                                            }
                                        }
                                        break result;
                                    }
                                    Ok(Stop::Abandon)
                                    | Err(mpsc::RecvTimeoutError::Disconnected) => break Ok(()),
                                    Err(mpsc::RecvTimeoutError::Timeout) => {
                                        if worker_flag.load(Ordering::Acquire) {
                                            break Ok(());
                                        }
                                        if failed {
                                            continue;
                                        }
                                        for grant in &mut active {
                                            if let Err(cause) = backend.renew(grant, ttl) {
                                                failed = true;
                                                for permit in worker_permits
                                                    .lock()
                                                    .map_err(|cause| cause.to_string())?
                                                    .iter()
                                                {
                                                    let _ = permit.revoke();
                                                }
                                                let _ = faults_tx.send(Some(cause.to_string()));
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                };
                for permit in worker_permits
                    .lock()
                    .map_err(|cause| cause.to_string())?
                    .iter()
                {
                    let _ = permit.revoke();
                }
                let _ = cancellation_end.send(Cancel::Stop);
                let _ = canceller.join();
                outcome
            })
            .map_err(|cause| cause.to_string())?;
        let driver = Self {
            stop,
            cancellation,
            cancelled,
            permits,
            thread: Some(thread),
            faults,
        };
        let grants = response.await.map_err(|cause| cause.to_string())??;
        Ok((driver, grants))
    }
    pub(crate) async fn shutdown(mut self) -> Result<(), String> {
        let _ = self.stop.send(Stop::Retire);
        if let Some(worker) = self.thread.take() {
            tokio::task::spawn_blocking(move || {
                worker
                    .join()
                    .map_err(|_| "global backend worker panicked".to_string())?
            })
            .await
            .map_err(|cause| cause.to_string())??;
        }
        Ok(())
    }
}
/// How often a starting host looks whether its previous grant has expired.
const OWN_GRANT_POLL: Duration = Duration::from_millis(250);

/// Takes back the unretired grant `previous` of this host ID's earlier process
/// ([`GlobalBackend::retire_own`]): at once when the operator vouches that it
/// stopped, otherwise once it expired unrenewed. A grant that changes meanwhile
/// (renewed, or taken by another process) has a live holder: refused.
fn take_back(
    backend: &mut GlobalBackend,
    previous: &ZoneLease,
    ttl: Duration,
    confirmed_stopped: bool,
) -> Result<(), String> {
    let zone = previous.zone_id;
    let started = std::time::Instant::now();
    let mut announced = false;
    loop {
        if backend
            .retire_own(previous, confirmed_stopped)
            .map_err(|cause| cause.to_string())?
        {
            return Ok(());
        }
        match backend
            .assignment(zone)
            .map_err(|cause| cause.to_string())?
        {
            // Its previous process retired it on its way out.
            Some(current) if current.retired && current.lease.epoch == previous.epoch => {
                return Ok(());
            }
            Some(current) if !current.retired && current.lease == *previous => {}
            _ => {
                return Err(format!(
                    "zone {} is being served by another process with host ID {}; stop it first",
                    zone.get(),
                    previous.host_id.as_str()
                ));
            }
        }
        if started.elapsed() > ttl + Duration::from_secs(1) {
            return Err(format!(
                "zone {}: the previous grant of host ID {} did not expire",
                zone.get(),
                previous.host_id.as_str()
            ));
        }
        if !announced {
            announced = true;
            eprintln!(
                "zone {}: waiting for this host ID's previous grant to expire (at most {} s); \
                 set MMORPG_CONFIRM_SOURCE_STOPPED=1 if its process is known to be stopped",
                zone.get(),
                ttl.as_secs()
            );
        }
        thread::sleep(OWN_GRANT_POLL);
    }
}

impl Drop for BackendWorker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        if let Ok(permits) = self.permits.lock() {
            for permit in permits.iter() {
                let _ = permit.revoke();
            }
        }
        let _ = self.cancellation.try_send(Cancel::Query);
        let _ = self.stop.try_send(Stop::Abandon);
    }
}

#[cfg(test)]
mod tests {
    use super::super::transfer_tests::Database;
    use super::*;

    /// #1097: a restarted host takes its own grant back, with its journal
    /// writer, only when the previous process is provably gone. Decided by
    /// grant states, not by how long anything took. Needs PostgreSQL
    /// (`MMORPG_CHARACTERS_POSTGRES_URL`); skipped without it.
    #[test]
    fn a_restart_takes_its_own_grant_back_only_once_it_expired_unrenewed() {
        let Some(database) = Database::create() else {
            return;
        };
        let mut backend = GlobalBackend::connect(BackendConfig {
            coordinator_primary_url: database.url.clone(),
            standby: None,
            timeout: Duration::from_secs(5),
        })
        .unwrap();
        let host = HostId::new("restarting-host").unwrap();
        let zone = ZoneId::new(901);
        let long = Duration::from_secs(30);

        // Crashed: the grant expires unrenewed, and the restart takes it back.
        let short = Duration::from_millis(50);
        let crashed = backend.grant(zone, host.clone(), 0, short).unwrap();
        let crashed = crashed.fence().lease.clone();
        take_back(&mut backend, &crashed, short, false).unwrap();
        let live = backend
            .grant(zone, host.clone(), crashed.epoch, long)
            .unwrap();
        assert_eq!(live.fence().lease.epoch, crashed.epoch + 1);

        // Still valid: never taken back by expiry.
        assert!(!backend.retire_own(&live.fence().lease, false).unwrap());

        // Hung, not stopped: renewed after the restart read it, so the restart refuses.
        let mut live = live;
        let read = live.fence().lease.clone();
        backend.renew(&mut live, 2 * long).unwrap();
        let refused = take_back(&mut backend, &read, long, false).unwrap_err();
        assert!(refused.contains("another process"), "{refused}");

        // Another host's live grant is never granted over.
        let other = HostId::new("other-host").unwrap();
        assert!(
            backend
                .grant(zone, other, live.fence().lease.epoch, long)
                .is_err()
        );

        // The operator vouches that it stopped: taken back at once, journal writer included.
        take_back(&mut backend, &live.fence().lease, long, true).unwrap();
        let vouched = backend
            .grant(zone, host, live.fence().lease.epoch, long)
            .unwrap();
        assert_eq!(vouched.fence().lease.epoch, live.fence().lease.epoch + 1);
    }
}
