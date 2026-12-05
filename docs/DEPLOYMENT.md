# Deploy a persistent Greyhaven world

An operator runs an invite-only persistent Greyhaven alpha on **one Linux server** with Docker: provision, start, stop, back up, restore and redeploy with repeatable commands, without Kubernetes or a cloud scheduler (#1355, [ADR 0014](adr/0014-single-server-greyhaven-deployment.md)). Everything is driven by [`deploy/greyhaven/greyhavenctl`](../deploy/greyhaven/greyhavenctl); `greyhavenctl help` lists the commands.

The world is the [durable host](NATIVE_CLIENT.md#postgresql-journals-and-s3-checkpoints) (#1139) serving Greyhaven (zone 1) with [dedicated world invitations](NATIVE_CLIENT.md#dedicated-world-invitations) ([ADR 0013](adr/0013-dedicated-world-invitations.md)): guests join through the owner's `moenarch.com` link and the owner approves each one.

## Topology

One Docker Compose project per world ([`compose.yaml`](../deploy/greyhaven/compose.yaml)):

| Service | Role | Listens on |
| --- | --- | --- |
| `primary` | PostgreSQL 17 primary: zone directory and grants, journal, characters | `127.0.0.1:MMORPG_PRIMARY_PORT` (15432) |
| `standby` | PostgreSQL 17 physical standby, streaming through a replication slot. The host confirms every acknowledged write on it and reads committed profiles from it | `127.0.0.1:MMORPG_STANDBY_PORT` (15433) |
| `objects` | RustFS 1.0.3 (S3-compatible), bucket `greyhaven-checkpoints` | `127.0.0.1:MMORPG_OBJECTS_PORT` (19000) |
| `host` | `mmorpg-zone-host` in the production persistence mode with `MMORPG_WORLD_INVITES`, on the server's network | WebRTC (guests); WebTransport UDP `MMORPG_PORT` and status TCP `MMORPG_STATUS_PORT` on `MMORPG_BIND_IP` (loopback) |
| `migrate`, `operator`, `objects-tool` | One-shot steps: schema migration, `retire`/`profile`, bucket copies | — |

The zone host never restarts on its own (`restart: "no"`): after a crash an operator confirms the old process stopped before the world is served again. The storage containers restart with Docker.

## Requirements

- Linux x86-64 with Docker Engine and the Compose plugin (`docker compose`), `curl`, `openssl` and `git`. A small server is enough for one zone: 2 vCPUs, 4 GB RAM, disk for the database, checkpoints and backups. Building the release needs about 5 GB of Docker build cache; build elsewhere and `docker load` if the server is smaller.
- Outbound HTTPS to `moenarch.com` (the setup service that registers the world and signals guests).
- A user in the `docker` group to run `greyhavenctl` (`docker` group membership is root-equivalent; whoever has it can read the containers' environment, including credentials).

## Network reachability

| Traffic | Direction | Port | Needed |
| --- | --- | --- | --- |
| Setup service (`https://moenarch.com`) | outbound | TCP 443 | always: registration, guest signalling, TURN credentials |
| Guests' WebRTC (DTLS) | inbound | UDP, the kernel's ephemeral range (`net.ipv4.ip_local_port_range`, usually 32768–60999) | for direct play; without it guests fall back to the setup service's TURN relay |
| WebTransport `MMORPG_PORT` | inbound | UDP 4433 | not for invited guests; keep closed (loopback) |
| Status `MMORPG_STATUS_PORT` | — | TCP 8080 | loopback only; `greyhavenctl status` reads it |
| PostgreSQL, RustFS | — | 15432, 15433, 19000 | loopback only |

WebRTC binds the interface holding the default route, or `MMORPG_WEBRTC_BIND_IP`. On a server with its public address on an interface, guests connect directly once the UDP range is open. Behind 1:1 NAT (most cloud VMs) the interface address is private and guests use the TURN relay unless the provider forwards UDP; the relay carries the same fenced session, never a second authority (Atlas 4.1.i145). The WebTransport listener still starts (it needs a certificate) but invited guests do not use it, and its claims need the owner's capability ([ADR 0013](adr/0013-dedicated-world-invitations.md)), so it stays on loopback. `provision` generates a self-signed certificate for it in `STATE/tls/`; replace `cert.pem`/`key.pem` with a CA-issued pair only if you deliberately expose WebTransport.

**Setup-service dependency.** The world's link lasts while the host renews its lobby. Persistent lobbies (seven-day cap, seat reuse) need [multiplayer-setup-service #90](https://github.com/moritzbrantner/multiplayer-setup-service/pull/90) deployed at moenarch.com. Until that redeploy, the service gives ordinary one-hour lobbies; the host registers a new one when each ends, so **the link changes about hourly** and the owner re-reads it with `greyhavenctl owner link`. Admitted guests return through any current link.

## Configuration and secrets

Copy [`greyhaven.env.example`](../deploy/greyhaven/greyhaven.env.example) outside the checkout (for example `/etc/greyhaven/greyhaven.env`) and point `greyhavenctl` at it with `--config FILE` or `MMORPG_DEPLOY_CONFIG`. It accepts the deployment's own settings listed there and any zone-host setting in [`host-env.txt`](../deploy/greyhaven/host-env.txt): every `MMORPG_*` variable the host reads, with its default and kind, generated from `HOST_ENV` in `crates/mmorpg-game-server/src/settings.rs` (a test fails when it is stale; `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-game-server --lib settings::` regenerates it). `greyhavenctl` passes every host setting the config sets through to the host and leaves the rest to the host's own defaults, so a new host setting needs no edit here. It refuses an unknown key, the host's `secret` variables (database URLs) and the ones it sets itself (container paths such as `MMORPG_CERT_PEM`, storage wiring, per-step modes, `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS`). Two values are this world's own because the host has no default for them: `MMORPG_HOST_ID` and `MMORPG_CHECKPOINT_S3_BUCKET`. `MMORPG_BIND_IP` applies to the serving host only; operator steps keep the host's loopback default. Invalid values (ports, `MMORPG_INVITES`, a non-loopback bind without invitations, more than one zone) fail before anything starts; the host itself rejects invalid tuning values at startup.

`MMORPG_STOP_TIMEOUT_S` (default 120) is the one bound on a graceful stop: `greyhavenctl stop` and compose's grace period use it, and the systemd unit waits for `greyhavenctl` (`TimeoutStopSec=infinity`) instead of keeping a second limit.

`provision` generates every credential into `MMORPG_STATE_DIR/secrets/` (directory 0700) and never prints them:

| Secret | Used by |
| --- | --- |
| `postgres-superuser` | PostgreSQL superuser: `migrate` (schema changes) and the operator's `psql`; never the serving host |
| `replication` | the standby's streaming login `greyhaven_replication` |
| `login-coordinator`, `login-journal`, `login-profiles` | the serving host's logins `greyhaven_coordinator` (`mmorpg_zone_coordinator`), `greyhaven_journal` (`mmorpg_zone_journal`) and `greyhaven_profiles` (`mmorpg_character_profiles`, standby reads); none can change schemas |
| `objects-access`, `objects-secret` | RustFS's key, used by the host and the backup copies |

The `*.env` files beside them are rendered from these on `provision`/`restore`. To rotate a login, delete its file and run `provision` again (it re-sets every login's password), then `restart`. Supplying your own values works the same way: write the file before `provision`.

## Release

```sh
git clone https://github.com/moenarch-games/mmorpg /opt/mmorpg && cd /opt/mmorpg
git checkout <commit>                       # the release to deploy
deploy/greyhaven/greyhavenctl build         # prints mmorpg-greyhaven:<commit>
```

The image builds `mmorpg-zone-host --features postgres` with `cargo build --release --locked` from the committed `Cargo.lock` and `rust-toolchain.toml` ([`Dockerfile`](../deploy/greyhaven/Dockerfile)); a dirty checkout is tagged `-dirty`. `mmorpg-zone-host --version` (and `greyhavenctl identity`) prints the release's commit, protocol ID and Greyhaven content revision; clients must match the protocol ID, and the content revision names the world content the checkpoints were written with. To build on another machine: `docker save mmorpg-greyhaven:<commit> | ssh server docker load`. Set `MMORPG_IMAGE` in the config to the tag.

## First deployment

```sh
sudo install -d -o greyhaven /srv/greyhaven /etc/greyhaven
cp deploy/greyhaven/greyhaven.env.example /etc/greyhaven/greyhaven.env   # set MMORPG_IMAGE
export MMORPG_DEPLOY_CONFIG=/etc/greyhaven/greyhaven.env
deploy/greyhaven/greyhavenctl provision      # secrets, TLS, primary + standby, bucket, migrate, logins
deploy/greyhaven/greyhavenctl bootstrap      # a new world; waits for /readyz and the registered link
deploy/greyhaven/greyhavenctl owner invite 24   # open the invitation for 24 h; prints the link
deploy/greyhaven/greyhavenctl owner status      # guests waiting for approval and their codes
deploy/greyhaven/greyhavenctl owner approve 49313ca20e0f
```

`provision` is idempotent. `bootstrap` refuses a world that already exists; every later start is `start`, which recovers the world and never silently creates or resets one. Optionally install [`systemd/greyhaven.service`](../deploy/greyhaven/systemd/greyhaven.service) (start at boot, graceful stop at shutdown) and [`greyhaven-backup.timer`](../deploy/greyhaven/systemd/greyhaven-backup.timer) (nightly backups), adjusting paths and user.

**Invitation readiness.** `start` and `bootstrap` wait for `/readyz`, then for the world's link: the host registers with the setup service only once the zone serves. `greyhavenctl status` shows the containers, readiness, the zone grant, the journal stream, the standby's replay lag and the invitation (`owner status`: link, expiry, guests). A missing link with a `problem` means the setup service is unreachable; the host keeps retrying and never falls back to an anonymous or new world.

## Daily operation

| Command | Effect |
| --- | --- |
| `status` | everything above; exit status 0 even when degraded, read the lines |
| `logs [-f]` | the host's log (no credentials; checked by the acceptance script) |
| `stop` | graceful drain (`SIGTERM`, up to `MMORPG_STOP_TIMEOUT_S`): final checkpoint, storage workers joined, zone grant retired. Exit code 0 means clean |
| `start` / `restart` | recover from the last snapshot ([ADR 0023](adr/0023-hot-zone-state-cold-database.md)) and serve |
| `owner …` | the [world-owner commands](NATIVE_CLIENT.md#dedicated-world-invitations) inside the host container |
| `ops …` | the [operator commands](#operations-and-incidents): status, inspection, audited release and drain |
| `profile CHARACTER` | committed level, experience, copper and revision from the standby |

## Operations and incidents

The host answers its operator over loopback (#1358, [ADR 0016](adr/0016-operator-visibility-and-administration.md)): `greyhavenctl ops …` runs `mmorpg-zone-host --operator` in the host container with the per-run capability in `STATE/operator/operator-control.json` (0600; deleted when the host stops, never backed up). Without that file nothing answers, and a wrong capability gets no answer at all. `/healthz`, `/readyz` and `/status` on the status port stay as they are, unauthenticated, loopback only and free of per-zone storage detail.

`ops mark [LABEL]` marks a playtest incident when the host runs with `MMORPG_DIAGNOSTICS_DIR`: it writes a bounded, numeric incident bundle of the host's recent work, with no player data ([playtest diagnostics](DIAGNOSTICS.md), #1496).

`ops status` (also part of `status`) reports, per zone and without any per-player data:

| Field | Meaning |
| --- | --- |
| `live` | every zone committed a tick within 5 s (a stalled tick or storage is not live, though `/healthz` still answers) |
| `ready` | serving, not draining, every grant current and no storage stopped (`/readyz` adds nothing per zone) |
| `degraded` | one line per problem, each naming `zone Z epoch E`: failing checkpoints, under 25 % journal headroom, stopped storage, lapsed grant, no recent commit |
| `zones[].epoch`, `permit` | the zone's grant epoch, whether this host's permit is current and how long until it needs its next renewal |
| `zones[].players` | active players, occupied sessions (including parked ones) and capacity |
| `storage.journal` | the last tick its storage worker took and the snapshot position, `lagTicks` (simulated but not yet handed to the worker), last and highest time the worker took for a batch (its cold writes, never a tick's wait), retained legacy journal batches/bytes (none once a world written before ADR 0023 took its first snapshot), `headroomPercent` |
| `storage.checkpoint` | last snapshot tick and age (a crash rolls back to it), published count, failures and the current failure streak; the last and slowest snapshot upload (`uploadMs`) and fenced transaction (`transactionMs`) |
| `storage.wal` | the local write-ahead log (`selective`, `wal`): frames, bytes, syncs and their mean and longest time; `durability`: each synced frame's time from queueing to the end of its sync, as buckets with p50/p99 bounds and the maximum; outcome entries logged at once (`loggedImportant`) and with the transient interval (`loggedTransient`) |
| `storage.recoveredTick`, `startup`, `phase` | where startup recovered the zone, `bootstrap`/`recover`/`resume`, `starting`/`serving`/`draining` |
| `transfers` | departure attempts and failures, arrivals and refused arrivals, accepted transfers awaiting retirement, arrivals awaiting their claim, the last failure (naming the zones) |

The host's log adds one-line `ops event=…` records with `zone=` and `epoch=`: `zone-recovered`, `host-serving`, `checkpoint-unavailable` (first failure of a streak and every tenth), `checkpoint-recovered`, `zone-storage-stopped`, `operator-release`, `operator-drain`, `operator-refused` (an unauthorized request) and `host-stopping`. None carries a credential, token, reason text or position.

| Command | Effect |
| --- | --- |
| `ops zone ZONE` | that zone's status plus its directory grant (epoch, host, retired, whether it is still renewed) and journal stream; also for a zone another host writes, to see whom a transfer waits on |
| `ops character ID` | committed revision, level, experience, copper and zone; the lease holder (zone, epoch); a pending transfer; whether it is bound here, to which session, and in which transfer phase |
| `ops release ID ZONE EPOCH --reason TEXT` | ends the character's session in `ZONE` at the next tick, as an expired reconnect slot ends: the zone journals the removal and commits the final record and lease release under its grant. `EPOCH` is the zone's epoch from `ops status`; any other epoch, another host's zone or a lapsed grant is refused before anything is recorded. A character in a transfer is refused (the transfer settles it) |
| `ops drain --reason TEXT` | the graceful stop of `stop` (final checkpoint, grants retired), audited |
| `ops audit [COUNT]` | the newest audit records: operation, time, actor, action, target, reason, zone, epoch, host, outcome |
| `ops ledger` | totals of the world's committed grant receipts, the top five characters by receipts, and anomalies: world loot granted twice for one creature life, receipts past the journal's committed end, characters within 10 % of the admission receipt bound (Atlas 3.2.i1112) |

Every mutation names an actor (the Unix user running `greyhavenctl`, or `--actor`), a reason and an operation ID (generated, or `--operation ID`, printed in the answer). The zone's own journal writer records it in `mmorpg_persistence.operator_audit` inside a transaction fenced by its grant **before** it acts, then records the outcome; a stale writer records nothing and does nothing. Repeating an operation ID returns the recorded outcome without acting again. The audit is in the database, so `backup` keeps it.

### Incident playbook

| Symptom in `ops status` / log | Cause | Action |
| --- | --- | --- |
| `degraded: zone Z epoch E: N checkpoint attempts failed`, `checkpoint-unavailable zone=Z epoch=E` | checkpoint store (RustFS) down or refusing writes: the zone keeps serving and writing logouts and handoffs, but its last snapshot ages, and with it what a crash would roll back | `status` (objects container), `docker compose logs objects`; once it is back the next snapshot succeeds (`checkpoint-recovered`) |
| `live: false`, growing `lagTicks` or `lastCommitAgeMs`, high `maxCommitMs` | PostgreSQL primary or standby slow or down. Ticks and acknowledgements never wait for storage (ADR 0023), so `lagTicks` up to the storage window (`MMORPG_MAX_UNCOMMITTED_MS`, 60 ticks per second) is the storage worker falling behind, delaying logouts and snapshots; at the window the world itself slows | `status` (standby `streaming`?); commits time out after `MMORPG_COMMIT_TIMEOUT_MS` and fence the zone |
| `permit.current: false`, `remainingMs` near 0 | grant renewal failing (PostgreSQL) | the host stops itself before another writer may start; [crash recovery](#crash-recovery) |
| `transfers.departureFailures` rising, `lastFailure: zone Z: departure toward zone D failed` | a **stuck transfer**: zone D has no host, or its host is unreachable | `ops zone D` shows its grant (none, retired, or not renewed); start or restore D's host. The player stays live at the source meanwhile |
| a guest's claim is refused, `ops character ID` shows it bound here | a **stuck character**: a crashed client's session still parked in reconnect grace | `ops release ID ZONE EPOCH --reason "…"`; the guest then joins again |
| a release answers `refused: … in transfer` | the character is mid-transfer | wait for the transfer to settle or fix its destination as above |

`python3 scripts/incident-exercise.py` repeats this playbook against a real host and PostgreSQL 17 in Docker (removed afterwards): checkpoint store refusing writes, a seam toward a zone without a host, a parked session; then the forged capability, stale epoch, wrong zone and missing reason that change nothing, the audited release, its repeat, and an audited drain.

## Crash recovery

A host killed abruptly (OOM, power loss, `docker kill`) leaves its zone grant unretired. `start` then refuses — `zone grant changed or its previous writer is not retired` — and `greyhavenctl` names the next step. Recovery is manual by design (Atlas 7.2.2; automatic failover is separate):

1. Make sure the old process is gone: `greyhavenctl status` shows the host `exited`, and no `mmorpg-zone-host` runs on the server (`ps -C mmorpg-zone-host`). After a reboot it is gone.
2. `greyhavenctl retire --confirm-stopped` retires exactly the grant it reads (the expected epoch), with `MMORPG_CONFIRM_SOURCE_STOPPED=1`. It refuses while the host container runs.
3. `greyhavenctl start` recovers the world at the next epoch from its last snapshot ([ADR 0023](adr/0023-hot-zone-state-cold-database.md)): creatures, corpses and ground loot come back as the snapshot had them (at most `MMORPG_CHECKPOINT_INTERVAL_TICKS`, 10 s by default, old); logouts and handoffs written since stand. Under the default `MMORPG_CRASH_LOSS=selective` the start then writes each character's latest outcome from the local write-ahead log to the database, once, and continues its session from it: a killed host loses no item, copper, experience, quest step or reward it logged, and a character's position is at most `MMORPG_WAL_TRANSIENT_TICKS` (5 s) old. A power loss or kernel crash may also lose the last `MMORPG_WAL_SYNC_MS` (100 ms) of outcomes; a lost disk loses the log, and the world then recovers as under `snapshot`. The host snapshots before it serves. Each character in the snapshot continues only while the store still holds exactly what the snapshot (or the log) wrote for it; one that logged out, was handed off or (under `events`) was written a reward since has its session ended on restart and logs in again with what the store holds. No reward is paid twice: a receipt commits with the record holding its reward.

A failed start (broken storage, bad config) retires the grants it took, so it needs no `retire`.

What a crash may lose is the config's `MMORPG_CRASH_LOSS` ([ADR 0023](adr/0023-hot-zone-state-cold-database.md), passed to the host): `selective` (the default) logs important outcomes with the batch that made them and positions every `MMORPG_WAL_TRANSIENT_TICKS` to a write-ahead log on the server's own disk (`STATE/wal`, synced every `MMORPG_WAL_SYNC_MS`, default 100) and applies them on recovery; `snapshot` rolls the world back to its last snapshot; `events` does too, but writes every reward to the database when it is paid, so rewards stand; `wal`, a diagnostic baseline, appends every batch's inputs to the log and replays them. The database otherwise sees only logins, logouts, handoffs and the snapshots. The log never leaves the server and is never backed up: `restore` and `destroy` clear it, a world moved to another server recovers from its snapshot, and a lost disk loses what only the log held. The log of a writer a later one superseded is refused, and so is a log the other policy wrote: change `MMORPG_CRASH_LOSS` only after a graceful `stop`. `storage.wal` in the status reports the log's frames, bytes, syncs and durability delay (each frame's time from queueing to the end of its sync).

## Backup and retention

`greyhavenctl backup` writes `MMORPG_BACKUP_DIR/<UTC time>/` (default `STATE/backups`, 0700) and keeps the newest `MMORPG_BACKUP_KEEP` complete backups, deleting older ones. It runs while the world serves:

| File | Contents |
| --- | --- |
| `database.dump` | `pg_dump` of the primary: one consistent snapshot of grants, journal, characters, parties and instances |
| `roles.sql` | the migration's group roles and their memberships, without passwords or logins |
| `streams.tsv` | each zone stream's checkpoint reference inside that snapshot |
| `objects/` | the checkpoint bucket, copied **after** the snapshot. Checkpoint objects are immutable and verified in the store before the database references them, so every reference in the dump is present; the backup fails if one is missing |
| `invites/guest-access.json` | guests' public keys and character entitlements (the per-run owner capability is excluded) |
| `release.json`, `manifest`, `SHA256SUMS` | the release identity, instance, and checksums verified on restore |

A backup contains no credentials. Copy backups to a second disk or another location: they are the disaster recovery; the standby on the same server is not (Atlas 3.3.i145). Checkpoint objects are never deleted by the host, so the bucket (and each backup's `objects/`) grows with the world's age; pruning old timelines' objects is not provided yet.

## Restore

`greyhavenctl restore DIRECTORY` restores a backup into an **empty** instance and refuses one that already holds a world. It verifies the checksums, starts fresh storage, restores roles and database, migrates forward to the configured release, re-creates the serving logins with this instance's secrets, copies the checkpoint objects and checks them against the backup, and restores the guest entitlements. The backed-up world's last grant is still unretired in the copy, so `start` refuses until `retire --confirm-stopped`; the restored host then continues the same world and timeline from the dump's journal, at a later epoch.

- **Disaster recovery on the same server:** stop the host if it is running, `greyhavenctl destroy --yes-delete-world` (deletes the database and checkpoint volumes; secrets, invitation directory and backups stay), `restore`, `retire --confirm-stopped`, `start`. Progress after the backup is lost.
- **Moving to a new server:** stop the old world for good first, then `restore` on the new server. Never run both: they are separate databases, so fencing cannot stop two copies of the world from diverging.
- **Isolated restore drill:** a second config with its own `MMORPG_INSTANCE`, `MMORPG_STATE_DIR` and ports, and `MMORPG_INVITES=0` so the copy does not register a second public world (it then binds loopback only). `restore`, `retire --confirm-stopped`, `start`, compare `profile` and `status`, then `destroy --yes-delete-world`.

## Upgrade and rollback

A new release can change the database schema, the wire layout (its protocol ID) and the world content (its content revision). The world keeps every character's progress and its own state across all three ([ADR 0015](adr/0015-persistent-world-upgrades.md)):

```sh
deploy/greyhaven/greyhavenctl build          # the new release; note its tag
deploy/greyhaven/greyhavenctl backup         # the rollback point
deploy/greyhaven/greyhavenctl stop           # graceful: the journal ends at a final checkpoint
# set MMORPG_IMAGE to the new tag in the config
deploy/greyhaven/greyhavenctl migrate        # schema changes, with the superuser; serving logins cannot
deploy/greyhaven/greyhavenctl upgrade        # the stopped world to this release's protocol and content
deploy/greyhaven/greyhavenctl start
```

`upgrade` converts the world's last checkpoint and starts the next timeline from it under the same world identity, so committed rewards are never paid twice. It prints what it did: nothing (`already at this release's protocol and content`), the whole world carried over (unchanged content), or, for changed content, how many creatures stand again as their next life and whether ore veins and structures kept their state. Bodies, corpses and their loot, and a running raid start again as the new content authors them. It is safe to repeat; a failed run leaves the world unchanged.

It refuses, naming what to do, when:

| Refusal | Cause | Action |
| --- | --- | --- |
| `Stop its host gracefully first` | the zone's grant is not retired (the host runs or crashed) | `stop`; after a crash `retire --confirm-stopped`, then the next row |
| `journal holds N batches after its checkpoint` | the host did not stop cleanly, so its journal ends past its checkpoint; only the release that wrote it may replay it | set `MMORPG_IMAGE` back to that release, `start`, `stop`, then upgrade |
| `still holds N sessions` / `still binds characters` | players were in the world (or in reconnect grace) at the stop | `start` the old release with the invitation closed, wait until `status` shows no players, `stop` |
| `cannot upgrade a world saved under protocol …` | this release no longer reads that layout | upgrade through an intermediate release (the message lists the protocols it reads), or restore |
| `does not carry onto this content` | the new content refuses the world's state | keep the old release and report the message |

`start` refuses a checkpoint of another release with `run the upgrade step`, and refuses to start a different release over a journal its predecessor left unfolded.

Rollback constraints:

- Before `migrate` and `upgrade`, setting `MMORPG_IMAGE` back and `start` is a rollback. After either, the old release cannot serve the world: roll back by restoring the pre-upgrade backup (losing play since) with the old release, or roll forward with a fix. The old timeline's checkpoint objects stay in the bucket. `restore` notes when a backup's release differs from the configured one.
- Character records are read forward: a newer release reads every older record, an older release refuses records a newer one wrote.
- Content IDs (items, quests, creatures, areas) are never reused. A release that removes an item or quest a character still holds refuses that character's admission (the record is kept) until a release brings it back.
- Clients must match the release's protocol ID and content (`identity`); a client of another release is refused with both protocol IDs named, and guests update their game.
- `MMORPG_PERSISTENCE_MODE=reset` (a new empty timeline, characters kept) is deliberately not wrapped by `greyhavenctl`; see [the host modes](NATIVE_CLIENT.md#postgresql-journals-and-s3-checkpoints).

## Failure diagnostics

| Symptom in `start` / `status` | Cause | Action |
| --- | --- | --- |
| `previous writer is not retired` | crashed host's grant | [crash recovery](#crash-recovery) |
| `checkpoint storage unavailable: …` | RustFS down, wrong key, missing bucket | `status`, `docker compose logs objects`, `provision` (re-creates the bucket) |
| `character storage failed: db error: …` | PostgreSQL primary or standby down, wrong login | `status` (standby `streaming`?), `provision` (re-sets logins) |
| `schema … version` | release and database disagree | `migrate`, or restore the matching backup |
| `run the upgrade step` | another release saved the world | [`upgrade`](#upgrade-and-rollback), or set `MMORPG_IMAGE` back |
| `journal holds … batches` / `only that release may replay them` | the previous release did not stop cleanly | start that release once and stop it, then [upgrade](#upgrade-and-rollback) |
| `the standby is not streaming` | standby down or its slot lost | `docker compose logs standby`; the host refuses to serve without it |
| `config: …` | invalid or forbidden setting | fix the config; nothing was started |

Database failover is manual and not scripted: promoting the standby requires fencing the old primary first so it can never accept writes again, and the host must then be pointed at the promoted server. The supported recovery from a lost primary is `restore` from the latest backup.

## Verification

`python3 scripts/smoke-deployment.py` runs this runbook in Docker on one machine with a loopback setup service and headless native guests (`hosted-client-probe`): provision a clean instance and bootstrap; a guest is admitted and its position survives a graceful restart; an abrupt kill is refused until `retire`, then recovers the same world at a later epoch; a backup taken while serving restores into an isolated instance that refuses to serve until retired, continues the same world and timeline from the backup (journal and checkpoints advancing), returns the guest's committed profile exactly as backed up and the guest to the backed-up position, without the later progress; broken object-store and database credentials and invalid configs refuse to serve with a diagnosis; retention keeps the configured count; and no generated secret appears in any log, command output or backup. It needs Docker, the setup service checkout beside this repository (or `MMORPG_TEST_SETUP_SERVICE_DIR`) and `scripts/fetch-bundles.sh` for the probe build; `--image TAG` reuses a built release. Its guests do not earn rewards, so the restored profile's rewards are the starting values. It runs over loopback only: it is no evidence of NAT traversal or of the public setup service.

## On a rented server (not yet performed)

The local acceptance above ran on one development machine. On a real server the owner still needs to:

1. Rent a Linux x86-64 VM (2 vCPU, 4 GB, 40 GB+ disk) with a public IPv4, install Docker Engine + Compose, create the `greyhaven` user in the `docker` group.
2. Open inbound UDP to the ephemeral port range for direct WebRTC (or accept relayed play); keep every other inbound port closed except SSH.
3. Clone the repository at the release commit, `build` (or `docker load` an image built elsewhere), write `/etc/greyhaven/greyhaven.env`, `provision`, `bootstrap`, install the systemd units.
4. Redeploy multiplayer-setup-service with persistent lobbies (#90) at moenarch.com.
5. `owner invite`, join from a native client on another network through the link, approve, play; `restart`; join again.
6. Take a backup, copy it off the server, restore it into an isolated drill instance (`MMORPG_INVITES=0`), compare `profile` and `status`, destroy the drill.
7. Report the provider, region, whether guests connected directly or relayed, and any manual step that differed from this runbook.
