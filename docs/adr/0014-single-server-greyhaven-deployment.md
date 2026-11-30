# Single-server Greyhaven deployment

Status: implemented for #1355 and accepted locally in Docker (`scripts/smoke-deployment.py`); deployment on a rented server and the moenarch.com setup-service redeploy remain for the owner ([runbook](../DEPLOYMENT.md#on-a-rented-server-not-yet-performed)).

## Context

The durable host (#1139) and dedicated world invitations ([ADR 0013](0013-dedicated-world-invitations.md), #1353) can keep an invite-only Greyhaven world running, but an operator had no reproducible release, no topology for the production storage (PostgreSQL primary with a confirmed physical standby, S3 checkpoints) and no repeatable procedures for start, drain, crash recovery, backup, restore or upgrade. Atlas 7.2.i1157 puts reliable hosting before speculative fleet work, and 3.3.i145 asks for versioned backups with integrity checks and an explicit restore.

## Decision

**One Compose project per world on one Linux server**, driven by one operator script, `deploy/greyhaven/greyhavenctl`, and documented in [DEPLOYMENT.md](../DEPLOYMENT.md). No Kubernetes, cloud scheduler or new supervisor API: readiness is the host's existing `/readyz` and `/status`, plus the owner's `--world-owner status`.

- **Release.** A Docker image builds `mmorpg-zone-host --features postgres` with `--locked` from the committed `Cargo.lock` and `rust-toolchain.toml`, tagged by commit. `mmorpg-zone-host --version` reports the commit, protocol ID and Greyhaven content revision.
- **Topology.** PostgreSQL 17 primary and a streaming physical standby (replication slot), RustFS 1.0.3, and the host in the production persistence mode with `MMORPG_WORLD_INVITES` on the server's network (WebRTC binds a real interface). Storage, WebTransport and status bind loopback; guests use WebRTC through the setup service.
- **Config and secrets.** A non-secret config file accepts only known `MMORPG_*` settings and refuses credentials. Secrets are generated into a 0700 state directory and passed by file; the migration step uses the superuser, the serving host three logins holding only `mmorpg_zone_coordinator`, `mmorpg_zone_journal` and `mmorpg_character_profiles`.
- **Fail closed.** The host never restarts itself. A crash leaves its grant unretired, so a start is refused until the operator runs `retire --confirm-stopped`, which retires exactly the observed epoch. Invitations are on by default; without them the config must bind loopback.
- **Backup.** A `pg_dump` snapshot of the primary, the group roles without passwords, then a copy of the immutable checkpoint objects (published before the database references them, so every reference in the snapshot is present and verified), the guest entitlements and the release identity, with checksums and count-based retention.
- **Restore** goes into an empty instance only, migrates forward, and leaves the backed-up grant unretired, so the restored world serves only after the same explicit retirement, at a later epoch, continuing the same world and timeline.

## Consequences

- An operator can run and recover a world with documented commands; the opt-in acceptance script exercises them on one machine.
- The standby shares the server's failure domain: it satisfies the host's confirmation barrier, but backups copied off the server are the disaster recovery. Database failover stays manual and unscripted; `restore` is the supported recovery from a lost primary.
- One zone, one host and a single-node RustFS with one access key. The host never deletes checkpoint objects, so the bucket and backups grow until object pruning exists.
- Docker group members can read the containers' environment, credentials included.
- A rollback across a schema migration means restoring the pre-upgrade backup.
