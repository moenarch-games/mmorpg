//! The routing facts in the PostgreSQL directory (#1356, ADR 0018), beside the zone grants
//! of TECH-001 in `mmorpg_coordination`:
//!
//! - `hosts`: each host's current process and its heartbeat deadline;
//! - `placements`: each zone's configured host, moved only by an explicit command that names
//!   the host it expects to replace;
//! - `zone_routes`: the grant holder's announcement that it serves the zone at its epoch,
//!   written only under the zone's current grant (`lock_current_writer`).
//!
//! Hosts write through the directory role; the route service reads through the read-only
//! `mmorpg_zone_routes` role. Deadlines use the database clock, as grants do.
use std::fmt;
use std::time::Duration;

use mmorpg_core::ZoneId;
use mmorpg_postgres::Canceller;
use postgres::{Client, GenericClient, Row};

use super::{
    GrantFact, HostFact, HostProcess, Placement, PublishedFact, RouteFacts, valid_session_url,
};
use crate::postgres::{
    DirectoryStoreError, PostgresZoneDirectory, backend, duration, ensure_writer_in, integer,
};
use crate::{HostId, ZoneLease};

/// A placement command that met another placement than it expected.
#[derive(Debug)]
pub enum PlacementError {
    /// The zone is placed on another host than expected (`None`: it is unplaced).
    PlacedElsewhere(Option<Placement>),
    Store(DirectoryStoreError),
}

impl fmt::Display for PlacementError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PlacedElsewhere(Some(placement)) => write!(
                formatter,
                "zone {} is placed on host {} (revision {})",
                placement.zone_id.get(),
                placement.host_id.as_str(),
                placement.revision
            ),
            Self::PlacedElsewhere(None) => formatter.write_str("the zone has no placement"),
            Self::Store(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for PlacementError {}

impl From<DirectoryStoreError> for PlacementError {
    fn from(error: DirectoryStoreError) -> Self {
        Self::Store(error)
    }
}

/// One connection to the routing facts.
pub struct PostgresRoutes {
    client: Client,
    canceller: Canceller,
}

impl PostgresRoutes {
    /// Connects like [`PostgresZoneDirectory::connect`]: `timeout` bounds connecting and every
    /// statement, and a database at another directory schema version is refused.
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, DirectoryStoreError> {
        let (client, canceller) = PostgresZoneDirectory::connect(url, timeout)?.into_parts();
        Ok(Self { client, canceller })
    }

    #[must_use]
    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    /// Registers a new process of `host`, live for `ttl`, replacing any earlier process of
    /// the host: the routes that process published stop resolving. Call only once the host
    /// holds its zone grants, which already prove no other process of the host serves.
    pub fn register(
        &mut self,
        host: &HostId,
        ttl: Duration,
    ) -> Result<HostProcess, DirectoryStoreError> {
        let millis = duration(ttl)?;
        let row = self
            .client
            .query_one(
                "INSERT INTO mmorpg_coordination.hosts (host_id,process_id,expires_at) \
                 VALUES ($1,gen_random_uuid(),clock_timestamp()+$2::bigint*interval '1 millisecond') \
                 ON CONFLICT (host_id) DO UPDATE SET process_id=EXCLUDED.process_id, \
                 registered_at=clock_timestamp(),expires_at=EXCLUDED.expires_at \
                 RETURNING process_id::text",
                &[&host.as_str(), &millis],
            )
            .map_err(backend)?;
        Ok(HostProcess {
            host_id: host.clone(),
            process: row.get(0),
        })
    }

    /// Extends the process's heartbeat to `ttl` from now. [`DirectoryStoreError::Conflict`]
    /// once a newer process of the host registered.
    pub fn heartbeat(
        &mut self,
        process: &HostProcess,
        ttl: Duration,
    ) -> Result<(), DirectoryStoreError> {
        let millis = duration(ttl)?;
        let changed = self
            .client
            .execute(
                "UPDATE mmorpg_coordination.hosts \
                 SET expires_at=greatest(expires_at,clock_timestamp()+$3::bigint*interval '1 millisecond') \
                 WHERE host_id=$1 AND process_id=$2::text::uuid",
                &[&process.host_id.as_str(), &process.process, &millis],
            )
            .map_err(backend)?;
        if changed != 1 {
            return Err(DirectoryStoreError::Conflict);
        }
        Ok(())
    }

    /// Ends the process's registration and withdraws every route it published: a stopping
    /// host is not live. Doing it twice changes nothing.
    pub fn deregister(&mut self, process: &HostProcess) -> Result<(), DirectoryStoreError> {
        let mut transaction = self.client.transaction().map_err(backend)?;
        transaction
            .execute(
                "DELETE FROM mmorpg_coordination.zone_routes WHERE host_id=$1 AND process_id=$2::text::uuid",
                &[&process.host_id.as_str(), &process.process],
            )
            .map_err(backend)?;
        transaction
            .execute(
                "UPDATE mmorpg_coordination.hosts SET expires_at=least(expires_at,clock_timestamp()) \
                 WHERE host_id=$1 AND process_id=$2::text::uuid",
                &[&process.host_id.as_str(), &process.process],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)
    }

    /// Announces that `process` serves `lease`'s zone at `session_url`. Fenced: only the
    /// zone's current, unexpired grant holder publishes, and only from the host's live
    /// registration; anything else is [`DirectoryStoreError::Conflict`] (or `Expired`).
    pub fn publish(
        &mut self,
        lease: &ZoneLease,
        process: &HostProcess,
        session_url: &str,
    ) -> Result<(), DirectoryStoreError> {
        if process.host_id != lease.host_id || !valid_session_url(session_url, lease.zone_id) {
            return Err(DirectoryStoreError::Conflict);
        }
        let mut transaction = self.client.transaction().map_err(backend)?;
        transaction
            .batch_execute("SET LOCAL synchronous_commit=on")
            .map_err(backend)?;
        ensure_writer_in(&mut transaction, lease)?;
        let live: bool = transaction
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM mmorpg_coordination.hosts WHERE host_id=$1 \
                 AND process_id=$2::text::uuid AND expires_at>clock_timestamp())",
                &[&process.host_id.as_str(), &process.process],
            )
            .map_err(backend)?
            .get(0);
        if !live {
            return Err(DirectoryStoreError::Conflict);
        }
        transaction
            .execute(
                "INSERT INTO mmorpg_coordination.zone_routes (zone_id,epoch,host_id,process_id,session_url) \
                 VALUES ($1,$2,$3,$4::text::uuid,$5) ON CONFLICT (zone_id) DO UPDATE SET \
                 epoch=EXCLUDED.epoch,host_id=EXCLUDED.host_id,process_id=EXCLUDED.process_id, \
                 session_url=EXCLUDED.session_url,published_at=clock_timestamp()",
                &[
                    &i64::from(lease.zone_id.get()),
                    &integer(lease.epoch)?,
                    &lease.host_id.as_str(),
                    &process.process,
                    &session_url,
                ],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)
    }

    /// Withdraws the route `lease`'s holder published for its zone, if it is still the
    /// published one.
    pub fn withdraw(&mut self, lease: &ZoneLease) -> Result<(), DirectoryStoreError> {
        self.client
            .execute(
                "DELETE FROM mmorpg_coordination.zone_routes WHERE zone_id=$1 AND epoch=$2 AND host_id=$3",
                &[
                    &i64::from(lease.zone_id.get()),
                    &integer(lease.epoch)?,
                    &lease.host_id.as_str(),
                ],
            )
            .map_err(backend)?;
        Ok(())
    }

    /// The zone's placement, if it has one.
    pub fn placement(&mut self, zone: ZoneId) -> Result<Option<Placement>, DirectoryStoreError> {
        self.client
            .query_opt(
                "SELECT zone_id,host_id,revision FROM mmorpg_coordination.placements WHERE zone_id=$1",
                &[&i64::from(zone.get())],
            )
            .map_err(backend)?
            .map(|row| read_placement(&row))
            .transpose()
    }

    /// Every placement, by zone.
    pub fn placements(&mut self) -> Result<Vec<Placement>, DirectoryStoreError> {
        self.client
            .query(
                "SELECT zone_id,host_id,revision FROM mmorpg_coordination.placements ORDER BY zone_id",
                &[],
            )
            .map_err(backend)?
            .iter()
            .map(read_placement)
            .collect()
    }

    /// The static placement a starting host configures: an unplaced zone is placed on
    /// `host`; a zone already placed on it is kept; a zone placed on another host is refused,
    /// so the host never takes a zone an operator placed elsewhere.
    pub fn claim_placement(
        &mut self,
        zone: ZoneId,
        host: &HostId,
    ) -> Result<Placement, PlacementError> {
        self.client
            .execute(
                "INSERT INTO mmorpg_coordination.placements (zone_id,host_id,revision,actor,reason) \
                 VALUES ($1,$2,1,$2,'configured zone of a starting host') ON CONFLICT (zone_id) DO NOTHING",
                &[&i64::from(zone.get()), &host.as_str()],
            )
            .map_err(backend)?;
        let placement = self
            .placement(zone)?
            .ok_or(PlacementError::PlacedElsewhere(None))?;
        if &placement.host_id != host {
            return Err(PlacementError::PlacedElsewhere(Some(placement)));
        }
        Ok(placement)
    }

    /// The operator's explicit relocation: places `zone` on `to` if it is placed on
    /// `expected` (`None`: unplaced), recording who and why. Moving the placement moves no
    /// authority: the zone stays with its grant holder, unrouted, until that host stops and
    /// retires the grant, and only then can `to` take it.
    pub fn place(
        &mut self,
        zone: ZoneId,
        expected: Option<&HostId>,
        to: &HostId,
        actor: &str,
        reason: &str,
    ) -> Result<Placement, PlacementError> {
        if actor.is_empty() || reason.is_empty() || actor.len() > 128 || reason.len() > 512 {
            return Err(PlacementError::Store(backend(
                "a placement needs an actor and a reason",
            )));
        }
        let zone_key = i64::from(zone.get());
        let changed = match expected {
            Some(expected) => self
                .client
                .query_opt(
                    "UPDATE mmorpg_coordination.placements SET host_id=$3,revision=revision+1, \
                     actor=$4,reason=$5,changed_at=clock_timestamp() WHERE zone_id=$1 AND host_id=$2 \
                     RETURNING zone_id,host_id,revision",
                    &[&zone_key, &expected.as_str(), &to.as_str(), &actor, &reason],
                )
                .map_err(backend)?,
            None => self
                .client
                .query_opt(
                    "INSERT INTO mmorpg_coordination.placements (zone_id,host_id,revision,actor,reason) \
                     VALUES ($1,$2,1,$3,$4) ON CONFLICT (zone_id) DO NOTHING RETURNING zone_id,host_id,revision",
                    &[&zone_key, &to.as_str(), &actor, &reason],
                )
                .map_err(backend)?,
        };
        match changed {
            Some(row) => Ok(read_placement(&row)?),
            None => Err(PlacementError::PlacedElsewhere(self.placement(zone)?)),
        }
    }

    /// The zone's routing facts, read in one snapshot.
    pub fn facts(&mut self, zone: ZoneId) -> Result<RouteFacts, DirectoryStoreError> {
        read_facts(&mut self.client, zone)
    }
}

/// The zone's routing facts in one statement (one snapshot), by the database clock.
pub fn read_facts(
    client: &mut impl GenericClient,
    zone: ZoneId,
) -> Result<RouteFacts, DirectoryStoreError> {
    let row = client
        .query_one(
            "SELECT z.host_id AS grant_host,z.epoch AS grant_epoch,z.retired, \
             z.expires_at>clock_timestamp() AS grant_live, \
             floor(extract(epoch FROM z.expires_at)*1000)::bigint AS grant_expiry, \
             p.host_id AS placed, \
             r.host_id AS route_host,r.epoch AS route_epoch,r.process_id::text AS route_process,r.session_url, \
             h.process_id::text AS host_process,h.expires_at>clock_timestamp() AS host_live, \
             floor(extract(epoch FROM h.expires_at)*1000)::bigint AS host_expiry \
             FROM (SELECT $1::bigint AS zone_id) AS q \
             LEFT JOIN mmorpg_coordination.zones z ON z.zone_id=q.zone_id \
             LEFT JOIN mmorpg_coordination.placements p ON p.zone_id=q.zone_id \
             LEFT JOIN mmorpg_coordination.zone_routes r ON r.zone_id=q.zone_id \
             LEFT JOIN mmorpg_coordination.hosts h ON h.host_id=r.host_id",
            &[&i64::from(zone.get())],
        )
        .map_err(backend)?;
    let host_id = |column: &str| -> Result<Option<HostId>, DirectoryStoreError> {
        row.get::<_, Option<String>>(column)
            .map(|value| HostId::new(value).map_err(backend))
            .transpose()
    };
    let unsigned = |column: &str| -> Result<Option<u64>, DirectoryStoreError> {
        row.get::<_, Option<i64>>(column)
            .map(|value| u64::try_from(value).map_err(backend))
            .transpose()
    };
    let grant = match (host_id("grant_host")?, unsigned("grant_epoch")?) {
        (Some(host_id), Some(epoch)) => Some(GrantFact {
            host_id,
            epoch,
            retired: row.get("retired"),
            live: row.get("grant_live"),
            expires_at_ms: unsigned("grant_expiry")?.unwrap_or(0),
        }),
        _ => None,
    };
    let published = match (host_id("route_host")?, unsigned("route_epoch")?) {
        (Some(host_id), Some(epoch)) => Some(PublishedFact {
            host_id,
            epoch,
            process: row.get("route_process"),
            session_url: row.get("session_url"),
        }),
        _ => None,
    };
    let host = row
        .get::<_, Option<String>>("host_process")
        .map(|process| -> Result<HostFact, DirectoryStoreError> {
            Ok(HostFact {
                process,
                live: row.get("host_live"),
                expires_at_ms: unsigned("host_expiry")?.unwrap_or(0),
            })
        })
        .transpose()?;
    Ok(RouteFacts {
        zone_id: zone,
        placed: host_id("placed")?,
        grant,
        published,
        host,
    })
}

fn read_placement(row: &Row) -> Result<Placement, DirectoryStoreError> {
    Ok(Placement {
        zone_id: ZoneId::new(row.get::<_, i64>("zone_id").try_into().map_err(backend)?),
        host_id: HostId::new(row.get::<_, String>("host_id")).map_err(backend)?,
        revision: row.get::<_, i64>("revision").try_into().map_err(backend)?,
    })
}
