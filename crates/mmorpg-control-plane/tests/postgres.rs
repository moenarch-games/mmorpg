#![cfg(feature = "postgres")]
use mmorpg_control_plane::{
    ControlPlaneError, EntityId, HandoffAuthority, HandoffPhase, HandoffTicket, HostId, TransferId,
    ZoneLease,
    party::{InviteTarget, PartyRosterEntry},
    postgres::{
        DirectoryStoreError, PostgresHandoffs, PostgresParties, UnconfirmedZoneGrant, acquire_in,
        ensure_writer_in, migrate, read_assignment, renew_in, repair_directories,
        retire_expired_in, retire_in,
    },
    shared_directory::{DirectoryAuthority, DirectoryError},
};
use mmorpg_core::{CharacterId, ZoneId};
use postgres::{Client, Transaction};
use std::{
    sync::{Arc, Barrier},
    time::{Duration, Instant},
};

/// The database's URL, a client on it and a zone ID no earlier run used; `None` without a
/// database. The client holds the lock that serializes these tests, so keep it for the whole test.
fn database() -> Option<(String, Client, i64)> {
    let url = std::env::var("MMORPG_CHARACTERS_POSTGRES_URL").ok()?;
    let mut client = Client::connect(&url, postgres::NoTls).unwrap();
    migrate(&mut client).unwrap();
    client
        .execute("SELECT pg_advisory_lock($1)", &[&0x4d4d_5a44_5445_5354_i64])
        .unwrap();
    let first = client
        .query_one(
            "SELECT coalesce(max(zone_id),1000)+1 FROM mmorpg_coordination.zones",
            &[],
        )
        .unwrap()
        .get(0);
    Some((url, client, first))
}

/// One zone grant step in its own transaction, as a coordinator runs it.
fn step<R>(
    client: &mut Client,
    body: impl FnOnce(&mut Transaction<'_>) -> Result<R, DirectoryStoreError>,
) -> Result<R, DirectoryStoreError> {
    let mut transaction = client.transaction().unwrap();
    let result = body(&mut transaction)?;
    transaction.commit().unwrap();
    Ok(result)
}

fn acquire(
    client: &mut Client,
    zone: ZoneId,
    host: &str,
    expected_epoch: u64,
    ttl: Duration,
) -> Result<UnconfirmedZoneGrant, DirectoryStoreError> {
    let requested_at = Instant::now();
    let host = HostId::new(host).unwrap();
    step(client, |transaction| {
        acquire_in(transaction, zone, host, expected_epoch, ttl, requested_at)
    })
}

fn renew(
    client: &mut Client,
    grant: &UnconfirmedZoneGrant,
    ttl: Duration,
) -> Result<UnconfirmedZoneGrant, DirectoryStoreError> {
    let requested_at = Instant::now();
    step(client, |transaction| {
        renew_in(transaction, grant, ttl, requested_at)
    })
}

fn retire(client: &mut Client, lease: &ZoneLease) -> Result<(), DirectoryStoreError> {
    step(client, |transaction| retire_in(transaction, lease))
}

/// The durable handoff records follow the reference model's rules (#145):
/// fenced by both grants, idempotent per transfer, one unsettled transfer
/// per entity, `Accepted` as the decision point and a newer source epoch
/// speaking for a fenced one.
#[test]
fn postgres_handoffs_are_fenced_idempotent_and_decided_at_acceptance() {
    let Some((url, mut client, first)) = database() else {
        return;
    };
    let zone = |offset: i64| ZoneId::new(u32::try_from(first + offset).unwrap());
    let ttl = Duration::from_secs(30);
    let timeout = Duration::from_secs(5);
    let west = acquire(&mut client, zone(0), "west", 0, ttl).unwrap();
    let east = acquire(&mut client, zone(1), "east", 0, ttl).unwrap();
    let (west_lease, east_lease) = (west.lease().clone(), east.lease().clone());
    let mut handoffs = PostgresHandoffs::connect(&url, timeout).unwrap();
    handoffs.ensure_current(&west_lease).unwrap();
    assert_eq!(
        handoffs.current_lease(zone(1)).unwrap(),
        Some(east_lease.clone())
    );

    let transfer = TransferId::new(u64::MAX - u64::try_from(first).unwrap());
    let entity = EntityId::new(u64::MAX - 7 - u64::try_from(first).unwrap());
    let ticket = HandoffTicket {
        transfer_id: transfer,
        entity_id: entity,
        source: west_lease.clone(),
        destination: east_lease.clone(),
    };
    assert_eq!(
        handoffs.prepare(ticket.clone()).unwrap(),
        HandoffPhase::Prepared
    );
    assert_eq!(
        handoffs.prepare(ticket.clone()).unwrap(),
        HandoffPhase::Prepared
    );
    let other = HandoffTicket {
        transfer_id: TransferId::new(transfer.get() - 1),
        ..ticket.clone()
    };
    assert_eq!(
        handoffs.prepare(other.clone()),
        Err(ControlPlaneError::EntityTransferInProgress(entity))
    );
    assert_eq!(
        handoffs.prepare(HandoffTicket {
            destination: west_lease.clone(),
            source: east_lease.clone(),
            ..ticket.clone()
        }),
        Err(ControlPlaneError::TransferIdCollision(transfer))
    );
    assert_eq!(
        handoffs.commit(transfer, &west_lease),
        Err(ControlPlaneError::TransferNotAccepted(transfer))
    );
    assert_eq!(
        handoffs.accept(transfer, &west_lease),
        Err(ControlPlaneError::TransferLeaseMismatch(transfer))
    );
    assert_eq!(
        handoffs.accept(transfer, &east_lease).unwrap(),
        HandoffPhase::Accepted
    );
    assert_eq!(
        handoffs.accept(transfer, &east_lease).unwrap(),
        HandoffPhase::Accepted
    );
    assert_eq!(
        handoffs.abort(transfer, &west_lease),
        Err(ControlPlaneError::TransferAlreadyAccepted(transfer))
    );
    let record = handoffs.record(transfer).unwrap().unwrap();
    assert_eq!(record.phase, HandoffPhase::Accepted);
    assert!(record.ticket.source.same_authority(&west_lease));

    // The source host stops; a newer epoch of its zone commits for it.
    retire(&mut client, &west_lease).unwrap();
    assert!(handoffs.ensure_current(&west_lease).is_err());
    let successor = acquire(&mut client, zone(0), "west-2", west_lease.epoch, ttl).unwrap();
    assert_eq!(
        handoffs.commit(transfer, &west_lease),
        Err(ControlPlaneError::StaleLease {
            zone_id: zone(0),
            expected_epoch: west_lease.epoch,
            actual_epoch: successor.lease().epoch,
        })
    );
    assert_eq!(
        handoffs.commit(transfer, successor.lease()).unwrap(),
        HandoffPhase::Committed
    );
    assert_eq!(
        handoffs.commit(transfer, successor.lease()).unwrap(),
        HandoffPhase::Committed
    );

    // Settled, the entity may transfer again; an unaccepted one aborts.
    let again = HandoffTicket {
        source: successor.lease().clone(),
        ..other
    };
    assert_eq!(
        handoffs.prepare(again.clone()).unwrap(),
        HandoffPhase::Prepared
    );
    assert_eq!(
        handoffs
            .abort(again.transfer_id, successor.lease())
            .unwrap(),
        HandoffPhase::Aborted
    );
    assert_eq!(
        handoffs.accept(again.transfer_id, &east_lease),
        Err(ControlPlaneError::TransferAborted(again.transfer_id))
    );
    let third = TransferId::new(transfer.get() - 2);
    assert_eq!(
        handoffs
            .prepare(HandoffTicket {
                transfer_id: third,
                ..again.clone()
            })
            .unwrap(),
        HandoffPhase::Prepared
    );

    // #1096: the source never confirms the accepted transfer, yet the
    // destination zone sends the entity onward, which settles the arrival.
    let back = HandoffTicket {
        transfer_id: TransferId::new(transfer.get() - 3),
        entity_id: entity,
        source: east_lease.clone(),
        destination: successor.lease().clone(),
    };
    assert_eq!(
        handoffs.prepare(back.clone()),
        Err(ControlPlaneError::EntityTransferInProgress(entity))
    );
    assert_eq!(
        handoffs.accept(third, &east_lease).unwrap(),
        HandoffPhase::Accepted
    );
    assert_eq!(
        handoffs.prepare(HandoffTicket {
            transfer_id: TransferId::new(transfer.get() - 4),
            ..again
        }),
        Err(ControlPlaneError::EntityTransferInProgress(entity))
    );
    assert_eq!(handoffs.prepare(back).unwrap(), HandoffPhase::Prepared);
    assert_eq!(
        handoffs.record(third).unwrap().unwrap().phase,
        HandoffPhase::Committed
    );
    assert_eq!(
        handoffs.commit(third, successor.lease()).unwrap(),
        HandoffPhase::Committed
    );

    // #1146: settled records stay for their retention, then go; unsettled ones never do.
    handoffs
        .purge_settled(Duration::from_secs(3600), 1_000)
        .unwrap();
    assert_eq!(
        handoffs.commit(transfer, successor.lease()).unwrap(),
        HandoffPhase::Committed,
        "a retried step of a settled transfer answers as before"
    );
    std::thread::sleep(Duration::from_millis(5));
    assert!(handoffs.purge_settled(Duration::from_millis(1), 1).unwrap() <= 1);
    handoffs
        .purge_settled(Duration::from_millis(1), 1_000)
        .unwrap();
    for settled in [transfer, again.transfer_id, third] {
        assert_eq!(handoffs.record(settled).unwrap(), None);
    }
    assert_eq!(
        handoffs.commit(transfer, successor.lease()),
        Err(ControlPlaneError::UnknownTransfer(transfer))
    );
    assert_eq!(
        handoffs
            .record(TransferId::new(transfer.get() - 3))
            .unwrap()
            .unwrap()
            .phase,
        HandoffPhase::Prepared,
        "an unsettled record stays"
    );
}

/// #1146: a poll that changes nothing reads the shared directory without its lock, so it goes on
/// while another transaction holds the row; a change waits for the lock. A row this build cannot
/// decode is reported, left alone and repaired from its previous encoding.
#[test]
fn postgres_directories_read_without_a_lock_and_repair_an_undecodable_row() {
    let Some((url, mut client, first)) = database() else {
        return;
    };
    let zone = ZoneId::new(u32::try_from(first).unwrap());
    let grant = acquire(&mut client, zone, "west", 0, Duration::from_secs(30)).unwrap();
    let lease = grant.lease().clone();
    let mut host = PostgresParties::connect(&url, Duration::from_millis(500)).unwrap();
    let aria = CharacterId::new(format!("aria-{first}")).unwrap();
    let roster = [PartyRosterEntry {
        character: aria.clone(),
        player: 1,
        name: "Aria".into(),
    }];
    let sync = |directory: &mut mmorpg_control_plane::party::PartyDirectory, now: u64| {
        directory.sync_zone(zone, &roster, now);
    };
    host.transact(Some(&lease), &mut |directory, now| sync(directory, now))
        .unwrap();
    let revision = |client: &mut Client| -> i64 {
        client
            .query_one(
                "SELECT revision FROM mmorpg_coordination.party_directory",
                &[],
            )
            .unwrap()
            .get(0)
    };
    let written = revision(&mut client);

    let mut holder = Client::connect(&url, postgres::NoTls).unwrap();
    let mut locked = holder.transaction().unwrap();
    locked
        .execute(
            "SELECT 1 FROM mmorpg_coordination.party_directory FOR UPDATE",
            &[],
        )
        .unwrap();
    for _ in 0..3 {
        host.transact(Some(&lease), &mut |directory, now| sync(directory, now))
            .expect("an unchanged poll takes no lock");
    }
    let change = host.transact(Some(&lease), &mut |directory, now| {
        directory.sync_zone(zone, &[], now);
    });
    assert!(
        matches!(change, Err(DirectoryError::Backend(_))),
        "a change waits for the lock: {change:?}"
    );
    locked.rollback().unwrap();
    assert_eq!(revision(&mut client), written, "nothing was written");

    // A damaged encoding (a later write's, kept beside the good one) stops every host's
    // transactions with an error naming it, and no host overwrites it.
    host.transact(Some(&lease), &mut |directory, now| {
        directory.sync_zone(zone, &[], now);
    })
    .unwrap();
    client
        .execute(
            "UPDATE mmorpg_coordination.party_directory SET previous_revision=revision, \
             previous_format=format, previous_state=state, revision=revision+1, state='\\x010203'",
            &[],
        )
        .unwrap();
    let damaged = revision(&mut client);
    let mut other = PostgresParties::connect(&url, Duration::from_secs(5)).unwrap();
    for directory in [&mut host, &mut other] {
        let error = directory
            .transact(Some(&lease), &mut |directory, now| sync(directory, now))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("party directory (revision {damaged}, format 1)")),
            "{error}"
        );
    }
    assert_eq!(revision(&mut client), damaged);
    let report = repair_directories(&mut client, false).unwrap();
    assert!(
        report[0].contains(&format!("restores revision {}", damaged - 1)),
        "{report:?}"
    );
    assert!(
        report[1].contains("instance directory decodes"),
        "{report:?}"
    );
    let mut view = None;
    other
        .transact(Some(&lease), &mut |directory, now| {
            sync(directory, now);
            view = Some(directory.view(&aria, 0));
        })
        .unwrap();
    assert!(view.is_some());
    retire(&mut client, &lease).unwrap();
}

/// Two hosts share one party directory (#404): a party formed on one survives its member's
/// handoff to the other, and a host whose zone lease is gone changes nothing.
#[test]
fn postgres_parties_span_hosts_survive_a_handoff_and_fence_a_retired_zone() {
    let Some((url, mut client, first)) = database() else {
        return;
    };
    let zone = |offset: i64| ZoneId::new(u32::try_from(first + offset).unwrap());
    let ttl = Duration::from_secs(30);
    let timeout = Duration::from_secs(5);
    let west = acquire(&mut client, zone(0), "west", 0, ttl).unwrap();
    let east = acquire(&mut client, zone(1), "east", 0, ttl).unwrap();
    let (west_lease, east_lease) = (west.lease().clone(), east.lease().clone());
    let mut west_host = PostgresParties::connect(&url, timeout).unwrap();
    let mut east_host = PostgresParties::connect(&url, timeout).unwrap();

    let aria = CharacterId::new(format!("aria-{first}")).unwrap();
    let bren = CharacterId::new(format!("bren-{first}")).unwrap();
    let entry = |character: &CharacterId, player| PartyRosterEntry {
        character: character.clone(),
        player,
        name: character.as_str().to_owned(),
    };
    west_host
        .transact(Some(&west_lease), &mut |directory, now| {
            directory.sync_zone(zone(0), &[entry(&aria, 1), entry(&bren, 2)], now);
            let invite = directory
                .invite(&aria, &InviteTarget::Character(bren.clone()), now)
                .unwrap();
            directory.accept(&bren, invite, now).unwrap();
        })
        .unwrap();

    // Bren crosses to the other host, which reports it from there.
    west_host
        .transact(Some(&west_lease), &mut |directory, now| {
            directory.sync_zone(zone(0), &[entry(&aria, 1)], now);
        })
        .unwrap();
    let mut bren_view = None;
    east_host
        .transact(Some(&east_lease), &mut |directory, now| {
            directory.sync_zone(zone(1), &[entry(&bren, 9)], now);
            bren_view = Some(directory.view(&bren, 0));
        })
        .unwrap();
    let roster = bren_view.unwrap().roster.expect("still in the party");
    assert_eq!(roster.members.len(), 2);
    assert_eq!(roster.members[0].player, None, "the leader is elsewhere");
    assert_eq!(roster.members[1].player, Some(9));
    assert!(roster.members[0].online);

    // A retired zone's host is fenced before its body runs.
    retire(&mut client, &west_lease).unwrap();
    let result = west_host.transact(Some(&west_lease), &mut |_directory, _now| {
        panic!("a fenced transaction must not run")
    });
    assert_eq!(result, Err(DirectoryError::Fenced));
    retire(&mut client, &east_lease).unwrap();
}

#[test]
fn postgres_directory_persists_owner_expiry_and_epoch_without_resurrecting_writers() {
    let Some((url, mut client, zone)) = database() else {
        return;
    };
    migrate(&mut client).unwrap();
    let zone = ZoneId::new(zone.try_into().unwrap());
    let ttl = Duration::from_secs(30);
    let mut directory = Client::connect(&url, postgres::NoTls).unwrap();
    let first = acquire(&mut directory, zone, "first-process", 0, ttl).unwrap();
    assert_eq!(first.lease().epoch, 1);
    // The returned capability is explicitly unconfirmed, not a live permit.
    assert!(first.requested_at() <= Instant::now());
    assert_eq!(first.valid_for(), ttl);
    assert!(matches!(
        acquire(&mut directory, zone, "racing-process", 1, ttl),
        Err(DirectoryStoreError::Conflict)
    ));
    let renewed = renew(&mut directory, &first, Duration::from_secs(40)).unwrap();
    assert!(first.lease().same_authority(renewed.lease()));
    assert!(renewed.lease().expires_at_tick >= first.lease().expires_at_tick);
    drop(directory);
    let mut restarted = Client::connect(&url, postgres::NoTls).unwrap();
    assert_eq!(
        read_assignment(&mut restarted, zone)
            .unwrap()
            .unwrap()
            .lease,
        *renewed.lease()
    );
    // Simulate database expiry independently of the process-local test clock.
    client.execute("UPDATE mmorpg_coordination.zones SET expires_at=clock_timestamp()-interval '1 second' WHERE zone_id=$1", &[&i64::from(zone.get())]).unwrap();
    assert!(matches!(
        renew(&mut restarted, &renewed, ttl),
        Err(DirectoryStoreError::Expired)
    ));
    assert!(matches!(
        acquire(&mut restarted, zone, "after-expiry", 1, ttl),
        Err(DirectoryStoreError::Conflict)
    ));
    let mut transaction = client.transaction().unwrap();
    assert!(matches!(
        ensure_writer_in(&mut transaction, renewed.lease()),
        Err(DirectoryStoreError::Expired)
    ));
    transaction.rollback().unwrap();
    // Acknowledged source retirement permits exactly one epoch-advancing winner.
    retire(&mut restarted, renewed.lease()).unwrap();
    retire(&mut restarted, renewed.lease()).unwrap();
    let gate = Arc::new(Barrier::new(2));
    let attempts: Vec<_> = (0..2)
        .map(|index| {
            let url = url.clone();
            let gate = Arc::clone(&gate);
            std::thread::spawn(move || {
                let mut directory = Client::connect(&url, postgres::NoTls).unwrap();
                gate.wait();
                acquire(&mut directory, zone, &format!("successor-{index}"), 1, ttl)
            })
        })
        .collect();
    let grants: Vec<_> = attempts
        .into_iter()
        .filter_map(|thread| thread.join().unwrap().ok())
        .collect();
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].lease().epoch, 2);
    assert!(matches!(
        renew(&mut restarted, &first, ttl),
        Err(DirectoryStoreError::Expired)
    ));
    assert!(matches!(
        retire(&mut restarted, first.lease()),
        Err(DirectoryStoreError::Conflict)
    ));
    let mut transaction = client.transaction().unwrap();
    assert!(ensure_writer_in(&mut transaction, first.lease()).is_err());
    transaction.rollback().unwrap();
    let mut transaction = client.transaction().unwrap();
    transaction
        .batch_execute("SET LOCAL ROLE mmorpg_zone_fence_reader")
        .unwrap();
    ensure_writer_in(&mut transaction, grants[0].lease()).unwrap();
    transaction.commit().unwrap();
    let mut transaction = client.transaction().unwrap();
    transaction
        .batch_execute("SET LOCAL ROLE mmorpg_zone_fence_reader")
        .unwrap();
    assert!(
        transaction
            .execute(
                "UPDATE mmorpg_coordination.zones SET epoch=epoch+1 WHERE zone_id=$1",
                &[&i64::from(zone.get())]
            )
            .is_err()
    );
    transaction.rollback().unwrap();

    // #1097: a holder's own previous grant is retired on expiry only, never while valid.
    let own = ZoneId::new(zone.get() + 1);
    let short = acquire(
        &mut client,
        own,
        "restarting",
        0,
        Duration::from_millis(300),
    )
    .unwrap();
    let retire_expired = |client: &mut Client| {
        step(client, |transaction| {
            retire_expired_in(transaction, short.lease())
        })
        .unwrap()
    };
    assert!(!retire_expired(&mut client));
    acquire(&mut client, own, "restarting", short.lease().epoch, ttl)
        .err()
        .expect("an unexpired, unretired grant cannot be replaced");
    std::thread::sleep(Duration::from_millis(400));
    assert!(retire_expired(&mut client));
    assert!(!retire_expired(&mut client));
    let next = acquire(&mut client, own, "restarting", short.lease().epoch, ttl).unwrap();
    assert_eq!(next.lease().epoch, short.lease().epoch + 1);
}

/// #1356 (ADR 0018): a zone's route resolves only while its placement, current grant, the
/// holder's fenced publication and the publishing process's live registration agree. A
/// foreign host and a stale epoch cannot publish, an explicit relocation unroutes the zone
/// until its holder stops and the new host serves it, and a replaced or lapsed process's
/// route stops resolving.
#[test]
fn postgres_routes_follow_placement_grant_publication_and_liveness() {
    use mmorpg_control_plane::routing::{
        RouteRefusal, postgres::PlacementError, postgres::PostgresRoutes, resolve,
    };
    let Some((url, mut client, first)) = database() else {
        return;
    };
    let zone = ZoneId::new(u32::try_from(first).unwrap());
    let a = HostId::new(format!("route-a-{first}")).unwrap();
    let b = HostId::new(format!("route-b-{first}")).unwrap();
    let url_of = |host: &str| format!("https://{host}:4433/game/matches/zone-{}", zone.get());
    let ttl = Duration::from_secs(30);
    let timeout = Duration::from_secs(5);
    let mut routes = PostgresRoutes::connect(&url, timeout).unwrap();
    let route = |routes: &mut PostgresRoutes| resolve(&routes.facts(zone).unwrap());

    assert_eq!(route(&mut routes), Err(RouteRefusal::Unplaced));
    assert_eq!(routes.claim_placement(zone, &a).unwrap().revision, 1);
    assert_eq!(routes.claim_placement(zone, &a).unwrap().revision, 1);
    assert!(matches!(
        routes.claim_placement(zone, &b),
        Err(PlacementError::PlacedElsewhere(Some(_)))
    ));
    assert_eq!(route(&mut routes), Err(RouteRefusal::Unserved));
    let grant = acquire(&mut client, zone, a.as_str(), 0, ttl).unwrap();
    assert_eq!(route(&mut routes), Err(RouteRefusal::Unpublished));
    let process_a = routes.register(&a, ttl).unwrap();
    routes
        .publish(grant.lease(), &process_a, &url_of("a"))
        .unwrap();
    let published = route(&mut routes).unwrap();
    assert_eq!(
        (
            published.host_id.clone(),
            published.epoch,
            published.session_url
        ),
        (a.clone(), 1, url_of("a"))
    );

    // Another host cannot publish the zone, nor a route of another zone.
    let process_b = routes.register(&b, ttl).unwrap();
    let forged = ZoneLease {
        host_id: b.clone(),
        ..grant.lease().clone()
    };
    assert!(matches!(
        routes.publish(&forged, &process_b, &url_of("b")),
        Err(DirectoryStoreError::Conflict)
    ));
    assert!(
        routes
            .publish(
                grant.lease(),
                &process_a,
                "https://a:4433/game/matches/zone-1"
            )
            .is_err()
    );

    // Explicit relocation: only from the expected host; the zone is unrouted until its
    // holder stops and the new host serves it under the next epoch.
    assert!(matches!(
        routes.place(zone, Some(&b), &a, "operator", "wrong expectation"),
        Err(PlacementError::PlacedElsewhere(Some(_)))
    ));
    assert_eq!(
        routes
            .place(zone, Some(&a), &b, "operator", "move to b")
            .unwrap()
            .revision,
        2
    );
    assert_eq!(
        route(&mut routes),
        Err(RouteRefusal::Relocating {
            placed: b.clone(),
            holder: a.clone()
        })
    );
    retire(&mut client, grant.lease()).unwrap();
    assert_eq!(route(&mut routes), Err(RouteRefusal::Unserved));
    let grant_b = acquire(&mut client, zone, b.as_str(), 1, ttl).unwrap();
    assert_eq!(route(&mut routes), Err(RouteRefusal::Unpublished));
    // The retired epoch's holder can no longer publish.
    assert!(
        routes
            .publish(grant.lease(), &process_a, &url_of("a"))
            .is_err()
    );
    routes
        .publish(grant_b.lease(), &process_b, &url_of("b"))
        .unwrap();
    let moved = route(&mut routes).unwrap();
    assert_eq!((moved.host_id, moved.epoch), (b.clone(), 2));

    // A newer process of the host replaces the old one: the old route stops resolving and
    // the old process's heartbeat fails, until the new process publishes.
    let process_b2 = routes.register(&b, ttl).unwrap();
    assert_eq!(route(&mut routes), Err(RouteRefusal::HostUnavailable));
    assert!(matches!(
        routes.heartbeat(&process_b, ttl),
        Err(DirectoryStoreError::Conflict)
    ));
    routes
        .publish(grant_b.lease(), &process_b2, &url_of("b"))
        .unwrap();
    assert!(route(&mut routes).is_ok());
    routes.heartbeat(&process_b2, ttl).unwrap();

    // A process whose heartbeat lapses is not live.
    let process_b3 = routes.register(&b, Duration::from_millis(300)).unwrap();
    routes
        .publish(grant_b.lease(), &process_b3, &url_of("b"))
        .unwrap();
    assert!(route(&mut routes).is_ok());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(route(&mut routes), Err(RouteRefusal::HostUnavailable));
    // A graceful stop withdraws its routes.
    routes.heartbeat(&process_b3, ttl).unwrap();
    assert!(route(&mut routes).is_ok());
    routes.deregister(&process_b3).unwrap();
    assert_eq!(route(&mut routes), Err(RouteRefusal::Unpublished));
    retire(&mut client, grant_b.lease()).unwrap();
}
