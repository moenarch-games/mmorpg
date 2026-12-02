# Authorized global zone routing and static multi-host placement

Status: implemented for #1356 on the durable hosts, the route service and the native client; dynamic placement (#1361), automatic failover (#1360), browser routing and a deployed fleet remain (see [outstanding](#outstanding)).

## Context

TECH-007 lets an authorized client connect directly to the authoritative zone host, which the global backend's zone directory names; TECH-006 co-locates that routing boundary with the global character queries in one backend, keeping their data and authorization distinct. Until now the client named its zone host itself (`--url`), and a host knew its peers only from static configuration (`MMORPG_ZONE_ROUTES`), so a redirect notice carried whatever URL the source host was configured with. The durable hosts already share one fenced PostgreSQL directory (TECH-001: zone grants with epochs, handoff records, party and instance directories, #1139), accounts authenticate with OpenID Connect against server-owned rosters (ADR 0017), and infrastructure is demand-driven (Atlas 7.2.i1157): routing and placement start static, without a scheduler, service mesh or gameplay proxy.

## Decision

**What a route is.** The route to a zone is published only while four facts in the directory agree, read in one statement by the database clock (`mmorpg-control-plane::routing::resolve`):

1. **Placement**: the zone's configured placement names the host (`mmorpg_coordination.placements`).
2. **Grant**: that host holds the zone's current grant, unretired and unexpired: the one writer of its epoch.
3. **Publication**: the grant holder announced the zone as served at that epoch (`zone_routes`), written in a transaction that first takes `lock_current_writer` on the grant, so no other host and no older epoch can publish.
4. **Liveness**: the publishing process is the host's current registration (`hosts`) and its heartbeat has not lapsed.

Anything else is a refusal with a stable code (`unplaced`, `unserved`, `grant-expired`, `relocating`, `unpublished`, `host-unavailable`, `stale-epoch`) that the client resolves again after. A refusal never names another host, an older epoch or a replacement character. The answer carries the epoch and a validity bound (the earlier of the grant's and the heartbeat's expiry).

**Hosts.** A durable host (either PostgreSQL mode) with `MMORPG_PUBLIC_URL` (the `https://host:port` origin clients reach its WebTransport listener at) takes part:

- **Static placement.** Before taking any grant it claims the placement of each configured zone (`MMORPG_ZONE_IDS`): an unplaced zone is placed on it, a zone placed on another host refuses the start. Configuration stays the source of placement; the directory makes it visible and exclusive.
- **Identity and heartbeat.** Once its grants are held (which already prove no other process of its host ID serves, #1097) it registers a new process (a UUID per registration) and beats every third of `MMORPG_HOST_HEARTBEAT_TTL_MS` (15 s) on its own thread and database connection. A newer process of the same host replaces the registration; the older one then publishes nothing. A heartbeat that cannot be written lapses, and the routes stop resolving, which is the safe failure: a lapsed heartbeat moves no grant.
- **Publication.** When the host serves its zones it publishes each zone's session route under its grant; when it starts stopping (graceful stop, operator drain, a failure) it withdraws them and ends its registration before checkpointing and retiring the grants.

**Explicit relocation.** `mmorpg-zone-host --routes place ZONE HOST --from OLD --actor NAME --reason TEXT` moves a placement only from the host it names (or `--unplaced`), recording who, why and a revision. Moving a placement moves no authority: the zone stays with its grant holder, unrouted (`relocating`), until that host stops and retires the grant; the new host then takes the next epoch, recovers the zone from its journal and checkpoints (shared S3, or a shared checkpoint directory), and publishes. A host is never told to stop by the directory and two writers can never overlap: the grant's fencing is unchanged. `--routes list` and `--routes route ZONE` show placements and how a zone resolves now.

**The route service** (`mmorpg-zone-host --route-service`) is the global backend's routing module (TECH-006): HTTPS (rustls, HTTP/1.1, `MMORPG_CERT_PEM`/`MMORPG_KEY_PEM`), `POST /v1/route` with `{"character": ID | null}`:

1. **Authorization.** With `MMORPG_OIDC_ISSUER`/`MMORPG_OIDC_AUDIENCE` the request carries the player's ID token (`Authorization: Bearer`), verified exactly as account hosts verify it (ADR 0017); the account's standing must admit the token (revocation, blocking) and the server-owned roster must own the character. Otherwise (`unauthenticated`, `account-refused`, `not-your-character`) the refusal is final. Without an issuer it serves a trusted-LAN fleet, whose hosts accept unauthenticated claims anyway, beyond loopback only with `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1`.
2. **Place.** The character's authoritative zone comes from its committed record: the zone holding its lease (a live session, or the destination once a transfer was accepted: the cutover), else the zone it was saved in. A character never saved, or none named, starts in `MMORPG_START_ZONE`.
3. **Route.** That zone's facts, resolved as above; a lease taken under a newer epoch than the published route is `stale-epoch`.

It reads through `MMORPG_ROUTES_DATABASE_URL`, a login holding only the new `mmorpg_zone_routes` role: select on the grants' public columns, placements, publications and registrations, the committed character entries and the account rosters (directory migration 8, journal-schema migration 3). It writes nothing, holds no grant or character lease, and proxies no gameplay; requests are bounded (4 KiB bodies, 256 connections, 10 s each, 6000 a minute).

**Clients.** `mmorpg-client --directory https://routes:8443` resolves its character's route (with the account's token from `MMORPG_ACCOUNT_TOKEN_FILE` when set) and connects there directly. On a redirect notice it takes the destination's route from the directory once that names the destination (the transfer reached its cutover), never only from the notice. A session that cannot be resumed (its host stopped, restarted or gave the zone away) resolves again and claims the same character as a new session; never an anonymous or new one. `--certificate` pins the route service's certificate as it pins the zone hosts'. The zone host still admits every session (account sign-in, invitation or LAN claim) and fences the character's lease: a route is not a credential.

**Private instance slots.** A Redbrand Depths slot is an ordinary fenced zone (ADR 0009): configured on a host, placed, granted and published like any zone, and a character in a run is routed to its slot because the slot holds its lease.

**Not routed.** Dedicated invitation worlds (ADR 0013) are joined through their link over the setup service's WebRTC rendezvous; a host refuses `MMORPG_PUBLIC_URL` beside `MMORPG_WORLD_INVITES`. The setup service stays ephemeral rendezvous, never fleet or character authority.

## Consequences

- An initial join, a reconnect after a lost session and every walking or teleport transfer go where the directory publishes the character's authoritative zone at its current epoch; stale, unready, unhealthy or relocating routes are refused and re-resolved, never guessed.
- The directory schema moves to version 8 and the journal schema to 3: run the `migrate` step before starting this release.
- Host-to-host transfer links and the redirect notice's URL stay statically configured (`MMORPG_ZONE_ROUTES`); a routed client does not depend on the notice's URL.
- A host's graceful stop withdraws its routes first, so players are routed nowhere rather than to a stopping host; a crashed host's routes stop resolving within one heartbeat lifetime, before its grant expires.

## Evidence

`mmorpg-control-plane`: the resolver's unit tests and `postgres_routes_follow_placement_grant_publication_and_liveness` (PostgreSQL 17): foreign and stale-epoch publications refused, relocation only from the expected host, unrouted until the new holder publishes under the next epoch, replaced and lapsed processes unroutable, a graceful stop withdraws. `mmorpg-game-server/tests/zone_routing.rs`: two real durable hosts and the route service on its read-only login with account tokens: unauthenticated, forged, other-world, expired and foreign requests refused; a host refuses a zone placed elsewhere; initial join, seam cutover, host loss (`host-unavailable`), restart under a newer epoch, explicit relocation to a third host (`relocating`, then the new host under the next epoch), a waystone teleport and a revoked account. `scripts/smoke-handoff.py --routed`: the native client's autopilot walks and teleports between two hosts through the route service, PostgreSQL 17 over verify-full TLS.

## Outstanding

Dynamic placement and slot scheduling (#1361), automatic failover (#1360), browser clients through the route service, a public route-service deployment and its identity provider, and a global character query API beyond the `profile` mode stay separate work.
