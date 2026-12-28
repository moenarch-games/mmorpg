//! Live handoff between zone hosts on a trusted LAN (#145, ADR 0007).
//!
//! A [`HandoffHost`] drives the fenced transfer ([`crate::handoff`]) for the
//! zones one host runs, against live sessions:
//!
//! - **Source.** Every tick each zone publishes the players due to leave
//!   (seam crossings and waystone departures). The service freezes each one
//!   through a trusted host input, records the frozen transfer with the
//!   character's lease, prepares the handoff, offers the transfer to the
//!   destination zone's host over the transfer link and, once it accepted,
//!   commits and retires the source copy. The departed session then receives
//!   a redirect notice to the destination's route in place of its
//!   projection. A destination that refuses or cannot be reached leaves the
//!   source authoritative: the player is put back live and is not offered
//!   again until it leaves the crossing strip.
//! - **Destination.** An offered transfer is checked against the pending
//!   copy the source committed to the store (#1143), validated against the zone's
//!   content, accepted (the decision point) and takes over the character's
//!   lease. The character goes live when its client connects and claims it,
//!   and only once the source retired.
//!
//! Handoff records and zone-lease checks go through a [`HandoffAuthority`]
//! (the PostgreSQL directory in [`serve_handoff_character_host`]); the
//! characters through the shared character store.
//!
//! Departures toward different destination hosts run concurrently, one at
//! a time per destination (#1152), so a host that cannot be reached delays
//! only the players going to it. After one failed connect in a poll the
//! rest of that destination's departures wait for a later poll, and a
//! destination that keeps failing backs off by polls
//! ([`crate::handoff_schedule`]). Concurrency changes
//! no ownership rule: each departure is fenced by the source's zone lease
//! and the character's lease as before, and different departures concern
//! different characters.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use game_server::{ControlContext, LiveMatchHost, MatchId};
use mmorpg_characters::{CharacterLease, EntryBackend, StoreError};
use mmorpg_control_plane::{HandoffAuthority, ZoneLease};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterTransfer, ClassChoice, Departure, PlayerId,
    TransferId, ZoneId,
};
use tokio::net::TcpListener;

use crate::departures::{arrival_input, decline_input, freeze_input, take_back_input};
use crate::dev_characters::{DevCharacterStorage, message};
use crate::handoff::{
    HandoffError, HandoffStore, OutboundOutcome, OutboundRequest, Resolution, TransferZone,
    accept_inbound, activate_inbound, begin_outbound, reconcile_outbound, resolve_pending_handoff,
    retire_outbound, source_retired,
};
use crate::handoff_schedule::{ArrivalDeadlines, DepartureSchedule, Reach, depart_toward};
use crate::instance::InstanceService;
use crate::off_runtime::OffRuntime;
use crate::transfer_link::{
    LinkFailure, TcpLinks, TransferLinkHandler, TransferLinks, serve_transfer_link,
};
use crate::{HandoffChannel, Redirect, ZoneGameServerAdapter};

/// How often the service looks for departures.
const DEPARTURE_POLL: Duration = Duration::from_millis(50);

/// The live zones a handoff host drives through trusted host inputs: the
/// match host in production, in-process runtimes in tests.
pub trait ZoneInputs: Send + Sync + 'static {
    /// Whether the zones are served; host inputs need a serving host.
    fn serving(&self) -> bool;
    /// Applies a trusted input to the zone itself, whatever its sessions are doing.
    fn submit_to_zone(
        &self,
        id: &MatchId,
        payload: &[u8],
    ) -> impl Future<Output = Result<(), String>> + Send;
    /// Applies a trusted host input to `player`'s current connection.
    fn submit(
        &self,
        id: &MatchId,
        player: PlayerId,
        connection_epoch: u32,
        payload: &[u8],
    ) -> impl Future<Output = Result<(), String>> + Send;
}

impl ZoneInputs for LiveMatchHost<ZoneGameServerAdapter> {
    fn serving(&self) -> bool {
        self.is_serving()
    }

    async fn submit_to_zone(&self, id: &MatchId, payload: &[u8]) -> Result<(), String> {
        self.submit_match_input(id, payload)
            .await
            .map_err(|error| error.to_string())
    }

    async fn submit(
        &self,
        id: &MatchId,
        player: PlayerId,
        connection_epoch: u32,
        payload: &[u8],
    ) -> Result<(), String> {
        self.submit_host_input(id, player, connection_epoch, payload)
            .await
            .map_err(|error| error.to_string())
    }
}

/// One poll's departures toward one destination link (`None`: a zone of this
/// host, or one without a route), in zone and player order.
type DepartureGroups<'a> = BTreeMap<Option<&'a str>, Vec<(&'a LocalZone, Departure)>>;

/// How a peer zone's host is reached.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZoneRoute {
    /// The host's transfer link, `host:port`.
    pub link: String,
    /// The session route clients connect to for that zone.
    pub session: String,
}

/// One zone this host runs.
pub struct LocalZone {
    pub match_id: MatchId,
    pub lease: ZoneLease,
    pub channel: HandoffChannel,
}

/// A departure this host could not settle yet: its player stays frozen until it is.
#[derive(Clone)]
struct Unsettled {
    zone: ZoneId,
    player: PlayerId,
    lease: CharacterLease,
    /// Where the session goes if the destination accepted.
    redirect: Redirect,
}

#[derive(Clone)]
struct Inbound {
    transfer: CharacterTransfer,
    /// The character's lease once the transfer is accepted.
    lease: Option<CharacterLease>,
    /// When this host stops waiting for the client to claim it (#1146).
    deadline: Option<Instant>,
}

/// How long a destination keeps an accepted arrival for its client (#1146). An arrival nobody
/// claims by then releases its character's lease, so the character simply logs in again; its
/// record already stands in the destination zone.
pub const ARRIVAL_CLAIM_TIMEOUT: Duration = Duration::from_secs(120);

/// How soon an expired arrival is looked at again while its source has not retired, or while the
/// handoff authority or the character store could not be reached.
const ARRIVAL_RECHECK: Duration = Duration::from_secs(5);

/// The characters a handoff host's zones hold, as its transfers use them
/// (#1139): the durable zone workers in production, a shared character store
/// in the in-process tests. Every call runs off the async executor.
pub trait HostCharacters: Send + 'static {
    /// Runs a handoff step against `zone`'s store: steps of a durable zone
    /// commit with its ticks, under its grant.
    fn with_store<T>(
        &mut self,
        zone: ZoneId,
        step: impl FnOnce(&mut dyn HandoffStore) -> T,
    ) -> Result<T, String>;
    /// The lease of the character `player` plays in the zone, while it may leave.
    fn session_lease(
        &mut self,
        id: &MatchId,
        player: PlayerId,
    ) -> Result<Option<CharacterLease>, String>;
    /// The departing character's offer is out: it is between hosts until the
    /// offer settles, neither live nor writable here.
    fn set_aside(&mut self, id: &MatchId, player: PlayerId) {
        let _ = (id, player);
    }
    /// The departure settled: `Some` when the character is this zone's again,
    /// `None` when the destination holds it.
    fn settle(&mut self, id: &MatchId, player: PlayerId, kept: Option<CharacterLease>) {
        let _ = (id, player, kept);
    }
    /// Destination, before the arrival goes live: binds the accepted arrival to
    /// the claiming session. Returns the host inputs the session needs first
    /// (the character's reward receipts).
    fn adopt_arrival(
        &mut self,
        id: &MatchId,
        player: PlayerId,
        lease: &CharacterLease,
    ) -> Result<Vec<Vec<u8>>, String>;
    /// Destination: the session that adopted the arrival never made it live (its
    /// connection closed, or the source has not retired yet). Undoes
    /// [`Self::adopt_arrival`], so another session's claim, or the arrival's
    /// expiry, still finds it.
    fn return_arrival(
        &mut self,
        id: &MatchId,
        player: PlayerId,
        lease: &CharacterLease,
    ) -> Result<(), String>;
    /// Destination: an accepted arrival nobody claimed goes back to the store.
    fn release_arrival(&mut self, zone: ZoneId, lease: &CharacterLease) -> Result<(), StoreError>;
}

impl<B: EntryBackend + Send + 'static> HostCharacters for DevCharacterStorage<B> {
    fn with_store<T>(
        &mut self,
        _zone: ZoneId,
        step: impl FnOnce(&mut dyn HandoffStore) -> T,
    ) -> Result<T, String> {
        Ok(step(self))
    }

    fn session_lease(
        &mut self,
        id: &MatchId,
        player: PlayerId,
    ) -> Result<Option<CharacterLease>, String> {
        Ok(self.leases.get(&(id.clone(), player)).cloned())
    }

    /// The lease leaves the live set while the offer is out: a save pass in
    /// between must not take it for a lost session and release it.
    fn set_aside(&mut self, id: &MatchId, player: PlayerId) {
        self.leases.remove(&(id.clone(), player));
    }

    fn settle(&mut self, id: &MatchId, player: PlayerId, kept: Option<CharacterLease>) {
        let key = (id.clone(), player);
        match kept {
            Some(lease) => self.leases.insert(key, lease),
            None => self.leases.remove(&key),
        };
    }

    fn adopt_arrival(
        &mut self,
        id: &MatchId,
        player: PlayerId,
        lease: &CharacterLease,
    ) -> Result<Vec<Vec<u8>>, String> {
        self.leases.insert((id.clone(), player), lease.clone());
        Ok(Vec::new())
    }

    fn return_arrival(
        &mut self,
        id: &MatchId,
        player: PlayerId,
        _lease: &CharacterLease,
    ) -> Result<(), String> {
        self.leases.remove(&(id.clone(), player));
        Ok(())
    }

    fn release_arrival(&mut self, _zone: ZoneId, lease: &CharacterLease) -> Result<(), StoreError> {
        self.store.release(lease, None).map(|_| ())
    }
}

pub struct HandoffHost<
    S: HostCharacters,
    Z: ZoneInputs = LiveMatchHost<ZoneGameServerAdapter>,
    L: TransferLinks = TcpLinks,
> {
    host: Z,
    links: L,
    runtime: tokio::runtime::Handle,
    storage: Arc<Mutex<S>>,
    /// Owns a blocking PostgreSQL client in a durable host, dropped off the runtime.
    authority: OffRuntime<Mutex<Box<dyn HandoffAuthority + Send>>>,
    zones: BTreeMap<ZoneId, LocalZone>,
    routes: BTreeMap<ZoneId, ZoneRoute>,
    /// The connection epoch of each claimed session, for its host inputs.
    sessions: Mutex<BTreeMap<(MatchId, PlayerId), u32>>,
    inbound: Mutex<BTreeMap<TransferId, Inbound>>,
    /// The inbound transfers by the deadline their client has to claim them (#1146).
    arrivals: Mutex<ArrivalDeadlines<TransferId>>,
    /// Departures whose outcome this host could not settle yet, accepted (#1096) or not.
    unsettled: Mutex<BTreeMap<TransferId, Unsettled>>,
    link_timeout: Duration,
    next_transfer: AtomicU64,
    /// Departure polls and the destination links that failed to connect (#1152).
    schedule: Mutex<DepartureSchedule>,
    /// Resolves threshold entries and binds private runs (#404).
    instances: Option<Arc<InstanceService>>,
    /// Transfer outcomes for the operator status (#1358).
    counters: Arc<crate::operations::TransferCounters>,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, String> {
    mutex.lock().map_err(message)
}

impl<S: HostCharacters, Z: ZoneInputs, L: TransferLinks> HandoffHost<S, Z, L> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        host: Z,
        links: L,
        storage: Arc<Mutex<S>>,
        authority: Box<dyn HandoffAuthority + Send>,
        zones: Vec<LocalZone>,
        routes: BTreeMap<ZoneId, ZoneRoute>,
        link_timeout: Duration,
        instances: Option<Arc<InstanceService>>,
    ) -> Self {
        Self {
            host,
            links,
            runtime: tokio::runtime::Handle::current(),
            storage,
            authority: OffRuntime::new(Mutex::new(authority)),
            zones: zones
                .into_iter()
                .map(|zone| (zone.lease.zone_id, zone))
                .collect(),
            routes,
            sessions: Mutex::default(),
            inbound: Mutex::default(),
            arrivals: Mutex::default(),
            unsettled: Mutex::default(),
            link_timeout,
            // Transfer IDs only need to be unique; start at a random point.
            next_transfer: AtomicU64::new(RandomState::new().hash_one(std::process::id())),
            schedule: Mutex::default(),
            instances,
            counters: Arc::default(),
        }
    }

    /// The operator's view of this host's transfers (#1358): outcome counters, the last
    /// failure, and the transfers waiting on another host as of the last departure poll.
    /// Shared apart from the host, which owns blocking PostgreSQL clients.
    pub fn transfer_counters(&self) -> Arc<crate::operations::TransferCounters> {
        Arc::clone(&self.counters)
    }

    fn fresh_transfer_id(&self) -> TransferId {
        loop {
            let value = self.next_transfer.fetch_add(1, Ordering::Relaxed);
            if let Ok(id) = TransferId::new(value) {
                return id;
            }
        }
    }

    /// Remembers the session's connection epoch for its host inputs.
    pub(crate) fn track_session(&self, id: &MatchId, context: ControlContext) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.insert((id.clone(), context.player_id), context.connection_epoch);
        }
        if let Some(instances) = &self.instances {
            instances.track(id, context);
        }
    }

    fn live<'a>(
        &'a self,
        zone: &'a LocalZone,
        session: Option<(PlayerId, u32)>,
    ) -> LiveZone<'a, S, Z, L> {
        LiveZone {
            handoffs: self,
            zone,
            session,
            redirect: None,
        }
    }

    /// Destination: a claim of a character whose accepted transfer this host
    /// holds makes it live for the claiming session, once the source
    /// retired. `Ok(false)` when no such transfer is held.
    pub(crate) fn claim_arrival(
        &self,
        storage: &mut S,
        id: &MatchId,
        context: ControlContext,
        character: &CharacterId,
        class: ClassChoice,
    ) -> Result<bool, String> {
        let Some(zone) = self.zones.get(&crate::match_zone(id)?) else {
            return Ok(false);
        };
        let found = lock(&self.inbound)?
            .iter()
            .find(|(_, inbound)| {
                inbound.transfer.record.character_id == *character && inbound.lease.is_some()
            })
            .map(|(&transfer_id, inbound)| (transfer_id, inbound.clone()));
        let Some((transfer_id, inbound)) = found else {
            return Ok(false);
        };
        if inbound.transfer.record.class != class {
            return Err("stored character does not match the selected class/sex".into());
        }
        if let Some(instances) = &self.instances {
            instances.bind_for_arrival(id, context, character)?;
        }
        let lease = inbound.lease.clone().ok_or("the arrival has no lease")?;
        let mut live = self.live(zone, Some((context.player_id, context.connection_epoch)));
        let mut authority = lock(&self.authority)?;
        // The session is bound to the arrival before it goes live, so the tick that
        // makes it live finds its lease.
        let activated = storage
            .adopt_arrival(id, context.player_id, &lease)
            .and_then(|inputs| {
                inputs
                    .iter()
                    .try_for_each(|input| live.submit(input))
                    .map_err(message)?;
                activate_inbound(&mut live, &mut **authority, transfer_id, context.player_id)
                    .map_err(message)
            });
        if let Err(error) = activated {
            self.counters
                .arrival_refusals
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.counters.failed(
                zone.lease.zone_id.get(),
                &format!("arrival of transfer {} refused: {error}", transfer_id.get()),
            );
            if let Err(undo) = storage.return_arrival(id, context.player_id, &lease) {
                return Err(format!("{error}; the arrival was not returned: {undo}"));
            }
            return Err(error);
        }
        self.counters
            .arrivals
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        crate::crash_point::reached("destination-activated");
        lock(&self.inbound)?.remove(&transfer_id);
        if let Some(deadline) = inbound.deadline {
            lock(&self.arrivals)?.remove(deadline, transfer_id);
        }
        Ok(true)
    }

    /// Settles a character whose handoff is pending in the store before this
    /// host claims it in `zone_id` ([`resolve_pending_handoff`]): completed
    /// toward its destination, or taken back by a newer epoch of its source.
    /// The caller claims it afresh.
    pub(crate) fn resolve_pending(
        &self,
        storage: &mut S,
        zone_id: ZoneId,
        character: &CharacterId,
    ) -> Result<Resolution, String> {
        let zone = self
            .zones
            .get(&zone_id)
            .ok_or("this host does not run the zone")?;
        let mut authority = lock(&self.authority)?;
        storage
            .with_store(zone_id, |store| {
                resolve_pending_handoff(store, &mut **authority, &zone.lease, character)
            })?
            .map_err(message)
    }

    /// Source: starts a transfer for every player due to leave. Runs off the
    /// zone tick on a blocking worker. Departures toward different
    /// destination hosts run concurrently, each destination's in order; one
    /// that cannot be reached or backs off ([`crate::handoff_schedule`])
    /// leaves the rest of its players due for a later poll.
    pub fn process_departures(&self) {
        if !self.host.serving() {
            return;
        }
        self.settle_departures();
        self.expire_arrivals(Instant::now());
        // The operator's gauges (#1358): two stores per poll, off the zone tick.
        for (gauge, waiting) in [
            (
                &self.counters.unsettled_departures,
                lock(&self.unsettled).map(|u| u.len()),
            ),
            (
                &self.counters.awaiting_claim,
                lock(&self.inbound).map(|i| i.len()),
            ),
        ] {
            if let Ok(waiting) = waiting {
                gauge.store(waiting as u64, Ordering::Relaxed);
            }
        }
        let Ok(mut schedule) = lock(&self.schedule) else {
            return;
        };
        schedule.begin_poll();
        let mut groups = DepartureGroups::new();
        for zone in self.zones.values() {
            for due in zone.channel.departures() {
                let destination = due.destination.zone_id;
                let link = if self.zones.contains_key(&destination) {
                    None
                } else {
                    self.routes
                        .get(&destination)
                        .map(|route| route.link.as_str())
                };
                if link.is_none_or(|link| schedule.due(link)) {
                    groups.entry(link).or_default().push((zone, due));
                }
            }
        }
        drop(schedule);
        let run = |(link, departures): (Option<&str>, Vec<(&LocalZone, Departure)>)| {
            depart_toward(&self.schedule, link, departures, |(zone, due)| {
                let mut reach = Reach::Untried;
                let destination = due.destination.zone_id.get();
                self.counters
                    .departures
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if let Err(error) = self.depart(zone, due, &mut reach) {
                    eprintln!(
                        "zone {}: handoff of player {} failed: {error}",
                        zone.lease.zone_id.get(),
                        due.player
                    );
                    self.counters
                        .departure_failures
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    self.counters.failed(
                        zone.lease.zone_id.get(),
                        &format!("departure toward zone {destination} failed: {error}"),
                    );
                }
                reach
            });
        };
        if groups.len() <= 1 {
            groups.into_iter().for_each(run);
            return;
        }
        let run = &run;
        std::thread::scope(|scope| {
            for group in groups {
                scope.spawn(move || run(group));
            }
        });
    }

    /// Source: settles the departures an earlier poll could not, from their handoff records.
    /// An accepted one releases its frozen session to the destination, which owns the
    /// character whatever happens here (#1096). One nobody accepted puts its player back.
    fn settle_departures(&self) {
        let Ok(pending) = lock(&self.unsettled).map(|unsettled| unsettled.clone()) else {
            return;
        };
        for (transfer_id, departure) in pending {
            let Some(zone) = self.zones.get(&departure.zone) else {
                continue;
            };
            let epoch = lock(&self.sessions).ok().and_then(|sessions| {
                sessions
                    .get(&(zone.match_id.clone(), departure.player))
                    .copied()
            });
            let mut live = self.live(zone, Some((departure.player, epoch.unwrap_or_default())));
            live.redirect = Some(departure.redirect.clone());
            let settled = lock(&self.storage).and_then(|mut storage| {
                let mut authority = lock(&self.authority)?;
                let outcome = storage
                    .with_store(departure.zone, |store| {
                        reconcile_outbound(
                            &mut live,
                            store,
                            &mut **authority,
                            &zone.lease,
                            &departure.lease.character_id,
                            transfer_id,
                        )
                    })?
                    .map_err(message)?;
                self.settled(
                    &mut storage,
                    zone,
                    departure.player,
                    &departure.lease,
                    &outcome,
                )
            });
            if settled.is_ok()
                && let Ok(mut unsettled) = lock(&self.unsettled)
            {
                unsettled.remove(&transfer_id);
            }
        }
    }

    /// A departure has its outcome: the character is the destination's, or this zone's again.
    fn settled(
        &self,
        storage: &mut S,
        zone: &LocalZone,
        player: PlayerId,
        lease: &CharacterLease,
        outcome: &OutboundOutcome,
    ) -> Result<(), String> {
        match outcome {
            OutboundOutcome::Retired => {
                storage.settle(&zone.match_id, player, None);
                lock(&self.sessions)?.remove(&(zone.match_id.clone(), player));
            }
            OutboundOutcome::Restored(_) => {
                storage.settle(&zone.match_id, player, Some(lease.clone()));
            }
        }
        Ok(())
    }

    /// Destination: gives up the arrivals whose client did not claim them by their deadline
    /// (#1146), visiting only those. An accepted one releases its character's lease once its
    /// source retired, so the character logs in afresh where the transfer left it; one the
    /// source has not retired yet waits, since that source may still hold the frozen copy. A
    /// later claim finds no arrival and admits the character from the store, and a resent
    /// offer answers as for any character that logged out since.
    fn expire_arrivals(&self, now: Instant) {
        let Ok(due) = lock(&self.arrivals).map(|mut arrivals| arrivals.take_due(now)) else {
            return;
        };
        for transfer_id in due {
            if let Err(error) = self.expire_arrival(transfer_id, now) {
                eprintln!(
                    "unclaimed arrival {} not released: {error}",
                    transfer_id.get()
                );
            }
        }
    }

    fn expire_arrival(&self, transfer_id: TransferId, now: Instant) -> Result<(), String> {
        let mut storage = lock(&self.storage)?;
        let Some(inbound) = lock(&self.inbound)?.get(&transfer_id).cloned() else {
            return Ok(()); // Claimed or discarded meanwhile.
        };
        if inbound.deadline.is_none_or(|deadline| deadline > now) {
            return Ok(()); // Due again later.
        }
        let recheck = |host: &Self| -> Result<(), String> {
            let deadline = now + ARRIVAL_RECHECK;
            if let Some(inbound) = lock(&host.inbound)?.get_mut(&transfer_id) {
                inbound.deadline = Some(deadline);
            }
            lock(&host.arrivals)?.insert(deadline, transfer_id);
            Ok(())
        };
        if let Some(lease) = &inbound.lease {
            let retired = lock(&self.authority).and_then(|mut authority| {
                source_retired(&mut **authority, transfer_id).map_err(message)
            });
            // An authority that cannot answer is asked again, like one that says "not yet".
            if !matches!(retired, Ok(true)) {
                recheck(self)?;
                return retired.map(|_| ());
            }
            match storage.release_arrival(inbound.transfer.record.location.zone_id, lease) {
                Ok(()) => {}
                Err(StoreError::Backend(error)) => {
                    recheck(self)?;
                    return Err(error);
                }
                // The lease is no longer this host's: nothing left to release.
                Err(error) => eprintln!(
                    "unclaimed arrival {}: its lease was already gone: {error}",
                    transfer_id.get()
                ),
            }
            eprintln!(
                "zone {}: nobody claimed character {} in time; its lease is released",
                inbound.transfer.record.location.zone_id.get(),
                inbound.transfer.record.character_id.as_str()
            );
        }
        lock(&self.inbound)?.remove(&transfer_id);
        Ok(())
    }

    /// Moves one departing player; `reach` tells whether its destination's
    /// link answered.
    fn depart(&self, zone: &LocalZone, due: Departure, reach: &mut Reach) -> Result<(), String> {
        let key = (zone.match_id.clone(), due.player);
        let Some(epoch) = lock(&self.sessions)?.get(&key).copied() else {
            return Ok(());
        };
        let mut storage = lock(&self.storage)?;
        let Some(lease) = storage.session_lease(&zone.match_id, due.player)? else {
            return Ok(());
        };
        let source_zone = zone.lease.zone_id;
        let mut authority = lock(&self.authority)?;
        let mut live = self.live(zone, Some((due.player, epoch)));
        let destination_zone = due.destination.zone_id;
        let destination = authority.current_lease(destination_zone).map_err(message)?;
        let (Some(destination), Some(route)) = (destination, self.routes.get(&destination_zone))
        else {
            live.submit(&decline_input()).map_err(message)?;
            return Err(format!(
                "zone {} has no host to go to",
                destination_zone.get()
            ));
        };
        live.redirect = Some(Redirect {
            destination: destination_zone,
            route: route.session.clone(),
        });
        let transfer_id = self.fresh_transfer_id();
        let request = OutboundRequest {
            player: due.player,
            character: &lease,
            source: &zone.lease,
            destination: &destination,
            transfer_id,
            arrival: due.destination,
        };
        let begun = storage.with_store(source_zone, |store| {
            begin_outbound(&mut live, store, &mut **authority, &request)
        })?;
        let transfer = match begun {
            Ok(transfer) => transfer,
            // The zone refused the freeze (climbing, rolling, uncommitted
            // rewards): the player stays live and departs on a later poll.
            Err(HandoffError::Host(_)) if live.zone.channel.frozen(transfer_id).is_none() => {
                return Ok(());
            }
            Err(error) => return Err(error.to_string()),
        };
        crate::crash_point::reached("source-prepared");
        // A destination on this host is accepted in place, under the guards held here.
        let remote = !self.zones.contains_key(&destination_zone);
        let offered = if remote {
            // No host-wide guard is held across the network offer (#1098): the peer may be
            // offering to this host at the same moment, and its link handler here needs both
            // guards, as do this host's claims and saves. The frozen character is neither
            // live nor writable meanwhile (its handoff is pending in the store).
            storage.set_aside(&zone.match_id, due.player);
            drop(authority);
            drop(storage);
            let offered = self.runtime.block_on(self.links.offer(
                route.link.as_str(),
                &transfer,
                self.link_timeout,
            ));
            *reach = match offered {
                Err(LinkFailure::Unreachable(_)) => Reach::Unreachable,
                _ => Reach::Reached,
            };
            let offered = offered.map_err(message);
            storage = lock(&self.storage)?;
            authority = lock(&self.authority)?;
            offered
        } else {
            self.accept_local(&mut storage, &mut **authority, &transfer)
        };
        if offered.is_ok() {
            crate::crash_point::reached("source-accepted");
        }
        let outcome = storage
            .with_store(source_zone, |store| match &offered {
                Ok(()) => retire_outbound(
                    &mut live,
                    store,
                    &mut **authority,
                    &zone.lease,
                    &lease.character_id,
                    transfer_id,
                )
                .map(|()| OutboundOutcome::Retired),
                Err(_) => reconcile_outbound(
                    &mut live,
                    store,
                    &mut **authority,
                    &zone.lease,
                    &lease.character_id,
                    transfer_id,
                ),
            })
            .unwrap_or_else(|error| Err(HandoffError::Host(error)));
        match &outcome {
            Ok(outcome) => self.settled(&mut storage, zone, due.player, &lease, outcome)?,
            // Accepted or not, the outcome is unconfirmed: a later poll settles it.
            Err(_) => {
                if offered.is_ok() {
                    let gone = OutboundOutcome::Retired;
                    self.settled(&mut storage, zone, due.player, &lease, &gone)?;
                }
                lock(&self.unsettled)?.insert(
                    transfer_id,
                    Unsettled {
                        zone: source_zone,
                        player: due.player,
                        lease,
                        redirect: Redirect {
                            destination: destination_zone,
                            route: route.session.clone(),
                        },
                    },
                );
            }
        }
        drop(authority);
        drop(storage);
        match (outcome, offered) {
            (Ok(OutboundOutcome::Retired), _) => {}
            (Ok(OutboundOutcome::Restored(_)), Err(error)) => {
                return Err(format!("the destination did not accept: {error}"));
            }
            (Ok(OutboundOutcome::Restored(_)), Ok(())) => return Ok(()),
            (Err(error), _) => return Err(error.to_string()),
        }
        // Tell the destination the cutover is authorized; it checks the
        // record itself when the client claims, so a lost message is harmless.
        if self.zones.contains_key(&destination_zone) {
            return Ok(());
        }
        let _ = self.runtime.block_on(self.links.activate(
            route.link.as_str(),
            transfer_id,
            self.link_timeout,
        ));
        Ok(())
    }

    /// Accepts an offered transfer into one of this host's zones, with the character's lease
    /// and the handoff record under the caller's guards.
    fn accept_local(
        &self,
        storage: &mut S,
        authority: &mut (dyn HandoffAuthority + Send),
        transfer: &CharacterTransfer,
    ) -> Result<(), String> {
        let zone_id = transfer.record.location.zone_id;
        let zone = self
            .zones
            .get(&zone_id)
            .ok_or("this host does not run the destination zone")?;
        let transfer_id = transfer.transfer_id;
        let mut live = self.live(zone, None);
        let accepted = storage
            .with_store(zone_id, |store| {
                accept_inbound(&mut live, store, authority, &zone.lease, transfer.clone())
            })
            .unwrap_or_else(|error| Err(HandoffError::Host(error)))
            .inspect_err(|error| {
                if matches!(error, HandoffError::OfferMismatch(_)) {
                    eprintln!("refused a transfer link offer: {error}");
                }
            })
            .map_err(message);
        // A staged arrival waits for its client until its deadline (#1146), accepted or not.
        if let Some(inbound) = lock(&self.inbound)?.get_mut(&transfer_id) {
            if let Ok(acquired) = &accepted {
                inbound.lease = Some(acquired.lease.clone());
            }
            if inbound.deadline.is_none() {
                let deadline = Instant::now() + ARRIVAL_CLAIM_TIMEOUT;
                inbound.deadline = Some(deadline);
                lock(&self.arrivals)?.insert(deadline, transfer_id);
            }
        }
        accepted.map(|_| ())
    }

    /// Serves the transfer link, starts departures and reconciles the instance directory
    /// until the link fails. The instance service runs inside this future (#1430): it
    /// stops when a stopping host aborts the link, instead of running detached until the
    /// runtime shuts down.
    pub async fn run(self: Arc<Self>, listener: TcpListener) -> Result<(), String> {
        let instances = async {
            match &self.instances {
                Some(instances) => Arc::clone(instances).run().await,
                None => std::future::pending().await,
            }
        };
        let handler: Arc<dyn TransferLinkHandler> = self.clone();
        let link = serve_transfer_link(listener, handler);
        let departures = async {
            let mut interval = tokio::time::interval(DEPARTURE_POLL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let handoffs = Arc::clone(&self);
                let _ = tokio::task::spawn_blocking(move || handoffs.process_departures()).await;
            }
        };
        tokio::select! {
            result = link => result.map_err(message),
            () = departures => Ok(()),
            () = instances => Ok(()),
        }
    }
}

impl<S: HostCharacters, Z: ZoneInputs, L: TransferLinks> TransferLinkHandler
    for HandoffHost<S, Z, L>
{
    fn offer(&self, transfer: CharacterTransfer) -> Result<(), String> {
        let mut storage = lock(&self.storage)?;
        let mut authority = lock(&self.authority)?;
        self.accept_local(&mut storage, &mut **authority, &transfer)
    }

    fn activate(&self, transfer_id: TransferId) -> Result<(), String> {
        let mut authority = lock(&self.authority)?;
        if source_retired(&mut **authority, transfer_id).map_err(message)? {
            Ok(())
        } else {
            Err("the source has not retired the transfer".into())
        }
    }
}

/// A live zone's side of one transfer step, through host inputs and the
/// zone's [`HandoffChannel`].
struct LiveZone<'a, S: HostCharacters, Z: ZoneInputs, L: TransferLinks> {
    handoffs: &'a HandoffHost<S, Z, L>,
    zone: &'a LocalZone,
    /// The session the host inputs apply to.
    session: Option<(PlayerId, u32)>,
    /// Where a retired player is redirected.
    redirect: Option<Redirect>,
}

impl<S: HostCharacters, Z: ZoneInputs, L: TransferLinks> LiveZone<'_, S, Z, L> {
    fn submit(&self, payload: &[u8]) -> Result<(), HandoffError> {
        let (player, epoch) = self
            .session
            .ok_or_else(|| HandoffError::Host("no session for the host input".into()))?;
        self.handoffs
            .runtime
            .block_on(
                self.handoffs
                    .host
                    .submit(&self.zone.match_id, player, epoch, payload),
            )
            .map_err(HandoffError::Host)
    }

    fn inbound(&self) -> Result<MutexGuard<'_, BTreeMap<TransferId, Inbound>>, HandoffError> {
        self.handoffs
            .inbound
            .lock()
            .map_err(|error| HandoffError::Host(error.to_string()))
    }
}

impl<S: HostCharacters, Z: ZoneInputs, L: TransferLinks> TransferZone for LiveZone<'_, S, Z, L> {
    fn zone_id(&self) -> ZoneId {
        self.zone.lease.zone_id
    }

    fn freeze(
        &mut self,
        player: PlayerId,
        _character: CharacterId,
        transfer_id: TransferId,
        _arrival: CharacterLocation,
    ) -> Result<CharacterTransfer, HandoffError> {
        if self.session.map(|(session, _)| session) != Some(player) {
            return Err(HandoffError::Invalid("the freeze names another session"));
        }
        // The zone freezes toward the player's departure as of this input.
        self.submit(&freeze_input(transfer_id))?;
        let frozen = self
            .zone
            .channel
            .frozen(transfer_id)
            .ok_or_else(|| HandoffError::Host("the zone froze no transfer".into()))?;
        crate::crash_point::reached("source-frozen");
        Ok(frozen)
    }

    fn has_frozen(&self, transfer_id: TransferId) -> bool {
        self.zone.channel.frozen(transfer_id).is_some()
    }

    fn abort(&mut self, transfer_id: TransferId) -> Result<PlayerId, HandoffError> {
        let (player, _) = self
            .session
            .ok_or_else(|| HandoffError::Host("no session to restore".into()))?;
        // To the zone, not the session: its player may have disconnected or left meanwhile.
        self.handoffs
            .runtime
            .block_on(
                self.handoffs
                    .host
                    .submit_to_zone(&self.zone.match_id, &take_back_input(transfer_id)),
            )
            .map_err(HandoffError::Host)?;
        Ok(player)
    }

    fn retire(&mut self, transfer_id: TransferId) {
        if let Some(redirect) = self.redirect.clone() {
            self.zone.channel.retire(transfer_id, redirect);
        }
    }

    fn stage(&mut self, transfer: CharacterTransfer) -> Result<(), HandoffError> {
        let transfer_id = transfer.transfer_id;
        if let Some(staged) = self.inbound()?.get(&transfer_id) {
            return if staged.transfer == transfer {
                Ok(())
            } else {
                Err(HandoffError::Invalid("a different transfer has this ID"))
            };
        }
        // Validate against this zone's content without touching the live zone, or building one.
        let zone_id = self.zone_id();
        transfer.validate(zone_id, &mmorpg_greyhaven::content_for_zone(zone_id))?;
        self.inbound()?.insert(
            transfer_id,
            Inbound {
                transfer,
                lease: None,
                deadline: None,
            },
        );
        crate::crash_point::reached("destination-staged");
        Ok(())
    }

    fn has_staged(&self, transfer_id: TransferId) -> bool {
        self.inbound()
            .is_ok_and(|inbound| inbound.contains_key(&transfer_id))
    }

    fn discard(&mut self, transfer_id: TransferId) {
        if let Ok(mut inbound) = self.inbound() {
            inbound.remove(&transfer_id);
        }
    }

    fn activate(&mut self, transfer_id: TransferId, player: PlayerId) -> Result<(), HandoffError> {
        if self.session.map(|(session, _)| session) != Some(player) {
            return Err(HandoffError::Invalid("the arrival names another session"));
        }
        let transfer = self
            .inbound()?
            .get(&transfer_id)
            .map(|inbound| inbound.transfer.clone())
            .ok_or(HandoffError::Invalid("the transfer is not staged"))?;
        let input =
            arrival_input(&transfer).map_err(|error| HandoffError::Host(error.to_string()))?;
        self.submit(&input)
    }
}

#[cfg(test)]
mod tests;

#[cfg(feature = "postgres")]
pub(crate) use postgres_host::purge_settled_handoffs;
#[cfg(feature = "postgres")]
pub use postgres_host::{HandoffHostConfig, serve_handoff_character_host};

#[cfg(feature = "postgres")]
mod postgres_host {
    use std::collections::BTreeMap;
    use std::error::Error;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mmorpg_control_plane::HostId;
    use mmorpg_control_plane::postgres::PostgresHandoffs;
    use mmorpg_core::ZoneId;
    use tokio::sync::mpsc;

    use super::ZoneRoute;
    use crate::dev_characters::message;

    type HostResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

    /// A trusted-LAN zone host whose zone grants, journals, characters and
    /// handoff records live in one PostgreSQL database shared with its peer
    /// hosts (#145), with durable zone persistence (#1139).
    pub struct HandoffHostConfig {
        pub database_url: String,
        pub host_id: HostId,
        pub zone_ids: Vec<ZoneId>,
        /// Where this host's transfer link listens, `host:port`.
        pub link_address: String,
        /// How to reach the hosts of other zones.
        pub routes: BTreeMap<ZoneId, ZoneRoute>,
        pub reconnect_grace_ticks: u64,
        /// Zone grant lifetime; grants renew every third of it.
        pub grant_ttl: Duration,
        /// Bounds every database statement and link request.
        pub timeout: Duration,
        /// How long an emptied Redbrand Depths run stays resumable (#404).
        pub depths_grace: Duration,
        /// The operator vouches that this host ID's previous process is stopped, so its
        /// unexpired grants are taken back at once (`MMORPG_CONFIRM_SOURCE_STOPPED=1`).
        pub confirmed_stopped: bool,
        /// Where the zones' checkpoints live (`MMORPG_CHECKPOINT_DIR`), one directory
        /// per zone; S3 instead when `MMORPG_CHECKPOINT_S3_ENDPOINT` is set.
        pub checkpoint_directory: Option<PathBuf>,
        /// The dedicated world's invitation (`MMORPG_WORLD_INVITES`, #1353): guests
        /// join through its link instead of unauthenticated claims.
        pub invites: Option<crate::hosted_access::ManagedWorld>,
        /// The storage limits, pacing and checkpoint store both durable hosts read
        /// (`MMORPG_*`, [`crate::settings::DurableSettings`]).
        pub durable: crate::settings::DurableSettings,
    }

    /// Serves the configured zones durably (journals, checkpoints, character
    /// commits fenced by the zone grants) and hands characters to and from the
    /// peer hosts. A restart recovers the zones from their checkpoints and
    /// journals.
    pub async fn serve_handoff_character_host(
        config: HandoffHostConfig,
        transport: game_server::MatchHostWebTransportConfig,
        status: game_server::MatchHostStatusConfig,
        shutdown: mpsc::Receiver<()>,
    ) -> HostResult<()> {
        crate::persistence::serve_trusted_lan_host(
            config.database_url,
            config.host_id,
            config.zone_ids,
            config.reconnect_grace_ticks,
            config.grant_ttl,
            config.confirmed_stopped,
            config.checkpoint_directory,
            crate::persistence::HandoffSettings {
                link_address: config.link_address,
                routes: config.routes,
                timeout: config.timeout,
                depths_grace: config.depths_grace,
            },
            config.invites,
            config.durable,
            transport,
            status,
            shutdown,
        )
        .await
    }

    /// How long settled handoff records stay (#1146): a lost step of a settled transfer can be
    /// retried, and its outcome looked up, for a week.
    pub const SETTLED_HANDOFF_RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);
    /// How often a host deletes the settled records past the retention, and how many at most
    /// per statement.
    const HANDOFF_PURGE_INTERVAL: Duration = Duration::from_secs(10 * 60);
    const HANDOFF_PURGE_BATCH: u32 = 1_000;

    /// Deletes settled handoff records past [`SETTLED_HANDOFF_RETENTION`] every
    /// [`HANDOFF_PURGE_INTERVAL`], in batches, until the host stops. Every host does; deleting
    /// a record twice deletes nothing more.
    pub(crate) async fn purge_settled_handoffs(purger: PostgresHandoffs) {
        let purger = Arc::new(Mutex::new(purger));
        let mut interval = tokio::time::interval(HANDOFF_PURGE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let purger = Arc::clone(&purger);
            let purged = tokio::task::spawn_blocking(move || -> Result<u64, String> {
                let mut purger = purger.lock().map_err(message)?;
                let mut total = 0;
                loop {
                    let deleted = purger
                        .purge_settled(SETTLED_HANDOFF_RETENTION, HANDOFF_PURGE_BATCH)
                        .map_err(message)?;
                    total += deleted;
                    if deleted < u64::from(HANDOFF_PURGE_BATCH) {
                        return Ok(total);
                    }
                }
            })
            .await
            .map_err(message)
            .and_then(|result| result);
            match purged {
                Ok(0) => {}
                Ok(count) => eprintln!("deleted {count} settled handoff records"),
                Err(error) => eprintln!("settled handoff records not deleted: {error}"),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// #1142: a serving host never migrates; it refuses a database whose
        /// schema is behind this build, naming the migration step. Needs
        /// PostgreSQL (`MMORPG_CHARACTERS_POSTGRES_URL`, a login that may create
        /// databases); skipped without it.
        #[tokio::test]
        async fn a_serving_host_refuses_a_schema_it_would_have_to_migrate() {
            let Ok(url) = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL") else {
                return;
            };
            let name = format!(
                "mmorpg_unmigrated_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let mut scratch = url::Url::parse(&url).unwrap();
            scratch.set_path(&format!("/{name}"));
            let scratch = scratch.to_string();
            let admin_url = url.clone();
            let create = name.clone();
            tokio::task::spawn_blocking(move || {
                let mut admin = mmorpg_postgres::connect(&admin_url).unwrap();
                admin
                    .batch_execute(&format!("CREATE DATABASE {create}"))
                    .unwrap();
            })
            .await
            .unwrap();

            let serve = |database_url: String| async move {
                let (_stop, shutdown) = mpsc::channel(1);
                serve_handoff_character_host(
                    HandoffHostConfig {
                        database_url,
                        host_id: HostId::new("unmigrated-host").unwrap(),
                        zone_ids: vec![ZoneId::new(901)],
                        link_address: "127.0.0.1:0".into(),
                        routes: BTreeMap::new(),
                        reconnect_grace_ticks: 1,
                        grant_ttl: Duration::from_secs(3),
                        timeout: Duration::from_secs(5),
                        depths_grace: Duration::from_secs(1),
                        confirmed_stopped: false,
                        checkpoint_directory: Some(
                            std::env::temp_dir()
                                .join(format!("mmorpg-unmigrated-{}", std::process::id())),
                        ),
                        invites: None,
                        durable: crate::settings::DurableSettings {
                            // The default crash-loss policy, `selective` (#1581), logs to
                            // the host's own disk.
                            wal_dir: Some(
                                std::env::temp_dir()
                                    .join(format!("mmorpg-unmigrated-wal-{}", std::process::id())),
                            ),
                            ..crate::settings::HostSettings::from_env().unwrap().durable
                        },
                    },
                    game_server::MatchHostWebTransportConfig {
                        bind_ip: None,
                        port: 0,
                        certificate_pem: "unused-cert.pem".into(),
                        private_key_pem: "unused-key.pem".into(),
                        route_prefix: game_server::BrowserRoutePrefix::new("/game").unwrap(),
                        allowed_origins: None,
                        drain_grace: Duration::ZERO,
                    },
                    game_server::MatchHostStatusConfig { port: 0 },
                    shutdown,
                )
                .await
                .expect_err("a serving host refuses the schema")
                .to_string()
            };

            // Never migrated: nothing is created on the serving login's behalf.
            let refused = serve(scratch.clone()).await;
            assert!(refused.contains("is at version 0"), "{refused}");
            assert!(
                refused.contains("MMORPG_PERSISTENCE_MODE=migrate"),
                "{refused}"
            );

            // One migration behind: refused, and the database is left as it was.
            let behind = scratch.clone();
            let lock_url = url.clone();
            tokio::task::spawn_blocking(move || {
                // Migrations create cluster-wide roles: one test database at a time
                // (the lock the transfer tests take, #1139).
                let mut admin = mmorpg_postgres::connect(&lock_url).unwrap();
                admin
                    .batch_execute("SELECT pg_advisory_lock(1139)")
                    .unwrap();
                let mut client = mmorpg_postgres::connect(&behind).unwrap();
                mmorpg_control_plane::postgres::migrate(&mut client).unwrap();
                mmorpg_characters::postgres::migrate(&mut client).unwrap();
                admin
                    .batch_execute("SELECT pg_advisory_unlock(1139)")
                    .unwrap();
                client
                    .batch_execute(
                        "DELETE FROM mmorpg_coordination.migrations \
                         WHERE version = (SELECT max(version) FROM mmorpg_coordination.migrations)",
                    )
                    .unwrap();
            })
            .await
            .unwrap();
            let refused = serve(scratch.clone()).await;
            let previous = mmorpg_control_plane::postgres::SCHEMA_VERSION - 1;
            assert!(
                refused.contains(&format!("mmorpg_coordination is at version {previous}")),
                "{refused}"
            );
            let check = scratch.clone();
            let applied: Option<i32> = tokio::task::spawn_blocking(move || {
                mmorpg_postgres::connect(&check)
                    .unwrap()
                    .query_one(
                        "SELECT max(version) FROM mmorpg_coordination.migrations",
                        &[],
                    )
                    .unwrap()
                    .get(0)
            })
            .await
            .unwrap();
            assert_eq!(applied, Some(previous));

            tokio::task::spawn_blocking(move || {
                let mut admin = mmorpg_postgres::connect(&url).unwrap();
                admin
                    .batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)"))
                    .unwrap();
            })
            .await
            .unwrap();
        }
    }
}
