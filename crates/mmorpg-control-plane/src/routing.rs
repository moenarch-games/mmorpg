//! Authorized global zone routing (#1356, TECH-007, ADR 0018).
//!
//! A client learns which zone host to connect to from the directory, never by guessing
//! from a saved location or trusting a URL it was handed earlier. A route is published
//! only when four independent facts agree:
//!
//! - **placement**: the zone's configured (static) placement names the host; an operator
//!   moves it explicitly, never a scheduler;
//! - **grant**: that host holds the zone's current, unretired, unexpired grant, the one
//!   writer of the zone's epoch;
//! - **publication**: the grant holder announced the zone as served at that epoch, fenced by
//!   the grant (`lock_current_writer`), from its current process;
//! - **liveness**: the host process that published it is the host's current registration
//!   and its bounded heartbeat has not lapsed.
//!
//! Anything else is a [`RouteRefusal`] the client re-resolves after: there is no fallback
//! to another host, an older epoch or an anonymous character. Routing grants nothing: the
//! zone host still admits each session (account, invitation or LAN claim) and fences the
//! character's lease itself. This module only decides which facts make a route; the
//! PostgreSQL directory ([`postgres`]) stores them.

use std::fmt;

use mmorpg_core::ZoneId;

use crate::HostId;

#[cfg(feature = "postgres")]
pub mod postgres;

/// One running process of a host: its registration in the directory. A restarted host
/// registers a new process, so routes its previous process published stop resolving.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostProcess {
    pub host_id: HostId,
    /// Opaque, unique per registration (a UUID in PostgreSQL).
    pub process: String,
}

/// The current route to an authoritative zone: connect directly to `session_url`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZoneRoute {
    pub zone_id: ZoneId,
    pub host_id: HostId,
    /// The zone grant's epoch this route belongs to.
    pub epoch: u64,
    /// The WebTransport session route of the zone on that host.
    pub session_url: String,
    /// Database UNIX milliseconds after which this answer proves nothing: the earlier of the
    /// grant's expiry and the host's heartbeat expiry. Resolve again after it.
    pub valid_until_ms: u64,
}

/// Why no route is published for a zone. Every refusal is safe to re-resolve after; none
/// names another host to try.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RouteRefusal {
    /// No placement is configured for the zone.
    Unplaced,
    /// No host holds the zone's grant: never served, or retired by a stop.
    Unserved,
    /// The holder's grant lapsed unrenewed: its host stopped or lost the directory.
    GrantExpired,
    /// The placement names another host than the grant holder: an operator is relocating
    /// the zone and the old host has not stopped yet.
    Relocating { placed: HostId, holder: HostId },
    /// The grant holder has not published the zone as served at its epoch (starting,
    /// stopping, or only an older epoch's route remains).
    Unpublished,
    /// The publishing process is not the host's live registration: its heartbeat lapsed or
    /// a newer process of the host replaced it.
    HostUnavailable,
    /// The character's lease names a newer epoch than the published route: this answer
    /// is stale.
    StaleEpoch,
}

impl RouteRefusal {
    /// A stable code for the wire and for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unplaced => "unplaced",
            Self::Unserved => "unserved",
            Self::GrantExpired => "grant-expired",
            Self::Relocating { .. } => "relocating",
            Self::Unpublished => "unpublished",
            Self::HostUnavailable => "host-unavailable",
            Self::StaleEpoch => "stale-epoch",
        }
    }
}

impl fmt::Display for RouteRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unplaced => formatter.write_str("the zone has no configured placement"),
            Self::Unserved => formatter.write_str("no host serves the zone"),
            Self::GrantExpired => formatter.write_str("the zone's grant expired unrenewed"),
            Self::Relocating { placed, holder } => write!(
                formatter,
                "the zone is moving from host {} to host {}",
                holder.as_str(),
                placed.as_str()
            ),
            Self::Unpublished => {
                formatter.write_str("the zone's host has not published it as served")
            }
            Self::HostUnavailable => formatter.write_str("the zone's host is not live"),
            Self::StaleEpoch => formatter.write_str("the route is older than the character"),
        }
    }
}

impl std::error::Error for RouteRefusal {}

/// The zone grant as the directory holds it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GrantFact {
    pub host_id: HostId,
    pub epoch: u64,
    pub retired: bool,
    /// Unexpired by the database clock when read.
    pub live: bool,
    pub expires_at_ms: u64,
}

/// A grant holder's announcement that it serves the zone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishedFact {
    pub host_id: HostId,
    pub epoch: u64,
    pub process: String,
    pub session_url: String,
}

/// A host's current registration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostFact {
    pub process: String,
    /// Heartbeat unexpired by the database clock when read.
    pub live: bool,
    pub expires_at_ms: u64,
}

/// Everything the directory knows about one zone's route, read in one snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RouteFacts {
    pub zone_id: ZoneId,
    pub placed: Option<HostId>,
    pub grant: Option<GrantFact>,
    pub published: Option<PublishedFact>,
    /// The registration of the publishing host, if anything is published.
    pub host: Option<HostFact>,
}

/// The route the facts publish, or why there is none.
pub fn resolve(facts: &RouteFacts) -> Result<ZoneRoute, RouteRefusal> {
    let placed = facts.placed.as_ref().ok_or(RouteRefusal::Unplaced)?;
    let grant = facts
        .grant
        .as_ref()
        .filter(|grant| !grant.retired)
        .ok_or(RouteRefusal::Unserved)?;
    if !grant.live {
        return Err(RouteRefusal::GrantExpired);
    }
    if &grant.host_id != placed {
        return Err(RouteRefusal::Relocating {
            placed: placed.clone(),
            holder: grant.host_id.clone(),
        });
    }
    let published = facts
        .published
        .as_ref()
        .filter(|published| published.host_id == grant.host_id && published.epoch == grant.epoch)
        .ok_or(RouteRefusal::Unpublished)?;
    let host = facts
        .host
        .as_ref()
        .filter(|host| host.live && host.process == published.process)
        .ok_or(RouteRefusal::HostUnavailable)?;
    Ok(ZoneRoute {
        zone_id: facts.zone_id,
        host_id: grant.host_id.clone(),
        epoch: grant.epoch,
        session_url: published.session_url.clone(),
        valid_until_ms: grant.expires_at_ms.min(host.expires_at_ms),
    })
}

/// Where a character is authoritative, from its committed record: the zone holding its
/// lease (with that lease's zone epoch), else the zone it was saved in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharacterPlace {
    pub zone_id: ZoneId,
    /// The zone epoch of the character's lease, when a zone holds it live.
    pub lease_epoch: Option<u64>,
}

/// The route to `place`'s zone. A lease taken under a newer epoch than the published route
/// means this answer is stale; an older one is a zone that recovered since.
pub fn resolve_character(
    place: CharacterPlace,
    facts: &RouteFacts,
) -> Result<ZoneRoute, RouteRefusal> {
    debug_assert_eq!(place.zone_id, facts.zone_id);
    let route = resolve(facts)?;
    if place.lease_epoch.is_some_and(|epoch| epoch > route.epoch) {
        return Err(RouteRefusal::StaleEpoch);
    }
    Ok(route)
}

/// The session route a host publishes for `zone`: `origin` (`https://host:port`, no path)
/// joined with the route prefix and the zone's match ID. `None` for anything but a plain
/// HTTPS origin.
#[must_use]
pub fn session_url(origin: &str, route_prefix: &str, zone: ZoneId) -> Option<String> {
    let authority = origin.strip_prefix("https://")?;
    if authority.is_empty()
        || authority.contains(['/', '?', '#', '@', ' '])
        || !route_prefix.starts_with('/')
        || route_prefix.ends_with('/')
    {
        return None;
    }
    Some(format!("{origin}{route_prefix}/zone-{}", zone.get()))
}

/// Whether `url` is a route a host may publish for `zone`: HTTPS, ending in the zone's
/// match ID, without query or fragment.
#[must_use]
pub fn valid_session_url(url: &str, zone: ZoneId) -> bool {
    url.len() <= 512
        && url.starts_with("https://")
        && !url.contains(['?', '#', '@', ' '])
        && url.ends_with(&format!("/zone-{}", zone.get()))
}

/// A zone's configured placement. Revision counts its changes; a move names the host it
/// expects to replace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Placement {
    pub zone_id: ZoneId,
    pub host_id: HostId,
    pub revision: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(name: &str) -> HostId {
        HostId::new(name).unwrap()
    }

    fn served() -> RouteFacts {
        RouteFacts {
            zone_id: ZoneId::new(7),
            placed: Some(host("a")),
            grant: Some(GrantFact {
                host_id: host("a"),
                epoch: 3,
                retired: false,
                live: true,
                expires_at_ms: 9_000,
            }),
            published: Some(PublishedFact {
                host_id: host("a"),
                epoch: 3,
                process: "p1".into(),
                session_url: "https://a:4433/game/matches/zone-7".into(),
            }),
            host: Some(HostFact {
                process: "p1".into(),
                live: true,
                expires_at_ms: 5_000,
            }),
        }
    }

    #[test]
    fn agreeing_facts_publish_the_route_until_the_earlier_expiry() {
        let route = resolve(&served()).unwrap();
        assert_eq!(route.host_id, host("a"));
        assert_eq!(route.epoch, 3);
        assert_eq!(route.session_url, "https://a:4433/game/matches/zone-7");
        assert_eq!(route.valid_until_ms, 5_000);
    }

    #[test]
    fn each_missing_or_disagreeing_fact_refuses_the_route() {
        let refused = |change: fn(&mut RouteFacts)| {
            let mut facts = served();
            change(&mut facts);
            resolve(&facts).unwrap_err()
        };
        assert_eq!(refused(|f| f.placed = None), RouteRefusal::Unplaced);
        assert_eq!(refused(|f| f.grant = None), RouteRefusal::Unserved);
        assert_eq!(
            refused(|f| f.grant.as_mut().unwrap().retired = true),
            RouteRefusal::Unserved
        );
        assert_eq!(
            refused(|f| f.grant.as_mut().unwrap().live = false),
            RouteRefusal::GrantExpired
        );
        assert_eq!(
            refused(|f| f.placed = Some(HostId::new("b").unwrap())),
            RouteRefusal::Relocating {
                placed: host("b"),
                holder: host("a")
            }
        );
        // A route of an older epoch never stands for the current writer.
        assert_eq!(
            refused(|f| f.published.as_mut().unwrap().epoch = 2),
            RouteRefusal::Unpublished
        );
        assert_eq!(refused(|f| f.published = None), RouteRefusal::Unpublished);
        assert_eq!(
            refused(|f| f.host.as_mut().unwrap().live = false),
            RouteRefusal::HostUnavailable
        );
        assert_eq!(
            refused(|f| f.host.as_mut().unwrap().process = "p2".into()),
            RouteRefusal::HostUnavailable
        );
        assert_eq!(refused(|f| f.host = None), RouteRefusal::HostUnavailable);
    }

    #[test]
    fn a_character_lease_newer_than_the_route_is_stale() {
        let place = |lease_epoch| CharacterPlace {
            zone_id: ZoneId::new(7),
            lease_epoch,
        };
        assert!(resolve_character(place(None), &served()).is_ok());
        assert!(resolve_character(place(Some(2)), &served()).is_ok());
        assert!(resolve_character(place(Some(3)), &served()).is_ok());
        assert_eq!(
            resolve_character(place(Some(4)), &served()),
            Err(RouteRefusal::StaleEpoch)
        );
    }

    #[test]
    fn hosts_publish_only_https_routes_of_the_zone() {
        let zone = ZoneId::new(902);
        assert_eq!(
            session_url("https://east.lan:4434", "/game/matches", zone).as_deref(),
            Some("https://east.lan:4434/game/matches/zone-902")
        );
        assert_eq!(
            session_url("http://east.lan:4434", "/game/matches", zone),
            None
        );
        assert_eq!(
            session_url("https://east.lan/x", "/game/matches", zone),
            None
        );
        assert_eq!(
            session_url("https://east.lan", "/game/matches/", zone),
            None
        );
        assert!(valid_session_url(
            "https://east.lan:4434/game/matches/zone-902",
            zone
        ));
        assert!(!valid_session_url(
            "https://east.lan:4434/game/matches/zone-901",
            zone
        ));
        assert!(!valid_session_url(
            "https://east.lan:4434/game/matches/zone-902?resume=1",
            zone
        ));
    }
}
