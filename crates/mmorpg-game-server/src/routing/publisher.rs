//! A durable host's part in global routing (#1356, ADR 0018): the static placement of its
//! configured zones, a registration with a bounded heartbeat, and a grant-fenced route per
//! zone once the host serves it, withdrawn when it stops.
//!
//! The publisher runs on its own thread with its own blocking PostgreSQL client, so a slow
//! or unreachable directory never stalls a tick; a heartbeat that cannot be written simply
//! lapses and the host's routes stop resolving, which is the safe failure. It never takes,
//! renews or retires a grant: those stay with the durable host's backend worker.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use mmorpg_control_plane::routing::HostProcess;
use mmorpg_control_plane::routing::postgres::PostgresRoutes;
use mmorpg_control_plane::{HostId, ZoneLease};
use mmorpg_core::ZoneId;

/// How a durable host publishes its routes.
#[derive(Clone, Debug)]
pub struct RouteSettings {
    /// The origin clients reach this host's WebTransport listener at (`MMORPG_PUBLIC_URL`,
    /// `https://host:port`).
    pub origin: String,
    /// The session route prefix (`MMORPG_ROUTE_PREFIX`).
    pub route_prefix: game_server::BrowserRoutePrefix,
    /// How long one heartbeat keeps the host live; it beats every third of it.
    pub heartbeat_ttl: Duration,
}

impl RouteSettings {
    /// The session URL this host publishes for `zone`.
    pub fn session_url(&self, zone: ZoneId) -> Result<String, String> {
        let id = crate::zone_match_id(zone).map_err(|error| error.to_string())?;
        mmorpg_control_plane::routing::session_url(
            &self.origin,
            &self.route_prefix.match_path(&id),
            zone,
        )
        .ok_or_else(|| "MMORPG_PUBLIC_URL must be an https://host:port origin".to_string())
    }
}

/// Places every configured zone on `host` unless it is placed elsewhere, which refuses the
/// start: a host never serves a zone an operator placed on another host. Blocking.
pub fn claim_placements(
    database_url: &str,
    timeout: Duration,
    host: &HostId,
    zones: &[ZoneId],
) -> Result<(), String> {
    let mut routes = PostgresRoutes::connect(database_url, timeout).map_err(|e| e.to_string())?;
    for zone in zones {
        routes
            .claim_placement(*zone, host)
            .map_err(|error| format!("zone {} not placed on this host: {error}", zone.get()))?;
    }
    Ok(())
}

enum Signal {
    Serving,
    Stop,
}

/// The running publisher of one host process.
pub struct Publisher {
    signals: mpsc::Sender<Signal>,
    thread: Option<JoinHandle<()>>,
}

impl Publisher {
    /// Registers a new process of `host` and keeps its heartbeat; publishes `leases`' zones
    /// once [`Self::serving`] is called. Start it only after the grants are held.
    pub fn start(
        database_url: String,
        timeout: Duration,
        host: HostId,
        leases: Vec<ZoneLease>,
        settings: &RouteSettings,
    ) -> Result<Self, String> {
        let routes = leases
            .into_iter()
            .map(|lease| Ok((settings.session_url(lease.zone_id)?, lease)))
            .collect::<Result<Vec<_>, String>>()?;
        let ttl = settings.heartbeat_ttl;
        let (signals, received) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("route-publisher".into())
            .spawn(move || run(&database_url, timeout, &host, &routes, ttl, &received))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            signals,
            thread: Some(thread),
        })
    }

    /// The host serves its zones: publish their routes.
    pub fn serving(&self) {
        let _ = self.signals.send(Signal::Serving);
    }

    /// The host is stopping: withdraw its routes and end the registration, without waiting.
    pub fn withdraw(&self) {
        let _ = self.signals.send(Signal::Stop);
    }

    /// Withdraws the routes and ends the registration, then waits for the thread. Blocking.
    pub fn stop(mut self) {
        let _ = self.signals.send(Signal::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

fn run(
    url: &str,
    timeout: Duration,
    host: &HostId,
    routes: &[(String, ZoneLease)],
    ttl: Duration,
    signals: &mpsc::Receiver<Signal>,
) {
    let beat = (ttl / 3).max(Duration::from_millis(50));
    let mut connection: Option<PostgresRoutes> = None;
    let mut process: Option<HostProcess> = None;
    let mut serving = false;
    let mut published = false;
    let mut superseded = false;
    let mut wait = Duration::ZERO;
    loop {
        match signals.recv_timeout(wait) {
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Signal::Serving) => serving = true,
            Err(RecvTimeoutError::Timeout) => {}
        }
        wait = beat;
        if superseded {
            continue;
        }
        if connection.is_none() {
            match PostgresRoutes::connect(url, timeout) {
                Ok(connected) => connection = Some(connected),
                Err(error) => {
                    eprintln!(
                        "ops event=route-heartbeat-failed host={} error={error}",
                        host.as_str()
                    );
                    continue;
                }
            }
        }
        let Some(routes_db) = connection.as_mut() else {
            continue;
        };
        let beaten = match &process {
            None => routes_db.register(host, ttl).map(|registered| {
                eprintln!(
                    "ops event=host-registered host={} process={}",
                    host.as_str(),
                    registered.process
                );
                process = Some(registered);
            }),
            Some(current) => routes_db.heartbeat(current, ttl),
        };
        match beaten {
            Ok(()) => {}
            Err(mmorpg_control_plane::postgres::DirectoryStoreError::Conflict) => {
                // A newer process of this host registered: never fight it for the routes.
                eprintln!(
                    "ops event=host-superseded host={}: another process registered; this one publishes no routes",
                    host.as_str()
                );
                superseded = true;
                continue;
            }
            Err(error) => {
                eprintln!(
                    "ops event=route-heartbeat-failed host={} error={error}",
                    host.as_str()
                );
                connection = None;
                continue;
            }
        }
        if serving
            && !published
            && let Some(current) = &process
        {
            published = true;
            for (session_url, lease) in routes {
                if let Err(error) = routes_db.publish(lease, current, session_url) {
                    eprintln!(
                        "ops event=route-publish-failed zone={} epoch={} error={error}",
                        lease.zone_id.get(),
                        lease.epoch
                    );
                    published = false;
                } else {
                    eprintln!(
                        "ops event=route-published zone={} epoch={} url={session_url}",
                        lease.zone_id.get(),
                        lease.epoch
                    );
                }
            }
            if !published {
                connection = None;
            }
        }
    }
    // Stopping: no client is routed here any more.
    let Some(current) = process.filter(|_| !superseded) else {
        return;
    };
    let withdrawn = connection
        .map_or_else(|| PostgresRoutes::connect(url, timeout), Ok)
        .and_then(|mut routes_db| routes_db.deregister(&current));
    match withdrawn {
        Ok(()) => eprintln!("ops event=routes-withdrawn host={}", host.as_str()),
        Err(error) => eprintln!(
            "ops event=routes-withdraw-failed host={} error={error} (they lapse with the heartbeat)",
            host.as_str()
        ),
    }
}
