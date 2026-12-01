# Operator visibility and audited administration

Status: implemented for #1358 (2026-12-01); exercised locally against PostgreSQL 17 in Docker (`scripts/incident-exercise.py`), not yet on a rented server.

## Context

The durable host (#1139) runs the persistent Greyhaven world on one server ([ADR 0014](0014-single-server-greyhaven-deployment.md)). Its operator saw only game-server's `/healthz`, `/readyz` and a per-match `/status` (ready, draining, capacity), plus `greyhavenctl status`'s SQL peeks. A storage incident (checkpoint store refusing writes, a slow standby, a grant that stops renewing) was visible only when the zone stopped, and a guest whose character stayed bound to a crashed client's parked session could only wait out the reconnect grace or have someone edit rows by hand. #1358 asks for bounded, access-controlled diagnostics and a minimal set of authorized, audited interventions that go through the existing authority and persistence contracts, without a monitoring stack or admin UI.

## Decision

**Metrics where the facts already are.** Each zone's storage worker records, after every committed tick and checkpoint attempt, what it already holds into a per-zone set of relaxed atomics (`operations::ZoneOps`): committed tick and position, commit time (the publication gate's wait), the retained journal against its byte, batch and replay limits, checkpoint tick, age, count and failure streak, and whether storage stopped the writer. The permit reports its remaining validity; the handoff host counts departures, arrivals and their failures. Nothing is per player or per character, so cardinality is bounded by the zones a host writes. The status is assembled only when an operator asks. The recording is a fixed eight stores per committed tick (`zone-operations-tick` in `.performance/contract.json`).

**Liveness is not readiness.** `live`: every zone committed a tick within 5 s. `ready`: serving, not draining, every grant current, no stopped storage. `degraded` lists each problem with its zone and epoch. game-server's unauthenticated loopback endpoints stay unchanged; the detailed status is behind the operator capability. Structured `ops event=… zone=… epoch=…` log lines mark recovery, checkpoint failure and recovery, storage stop, operator actions and start/stop, rate-limited for failure streaks, never with credentials, tokens, reasons or positions.

**Access control by the world owner's pattern.** `MMORPG_OPERATOR_DIR` holds a lock (one host per directory) and a per-run 32-byte capability in `operator-control.json` (0600, directory 0700), deleted when the host stops; `mmorpg-zone-host --operator DIR …` presents it over loopback ([ADR 0013](0013-dedicated-world-invitations.md)'s owner control, a separate capability). A request without it gets no answer and an `operator-refused` log line. Whoever can read the state directory on the server is the operator, as for the owner and for `docker` group members already (ADR 0014).

**Interventions through game-owned paths, recorded first.**

- *Release a stuck character*: the operator names the character, its zone and the zone's epoch. The host refuses another epoch (a stale view), another host's zone and a lapsed grant before anything is recorded. Otherwise the character's player joins the zone's release queue, which the adapter's `expired_admissions` returns before the next tick: game-server removes the player as it removes an expired reconnect slot, the removal is journalled like any other, and the storage worker commits the character's final record and lease release in that tick's grant-fenced transaction. A character in a transfer, or an arrival waiting for its claim, is refused: the transfer protocol settles it. A tick without a request pays one atomic load.
- *Drain the host*: the existing graceful stop (final checkpoint, storage workers joined, grants retired), audited.
- *Audit*: `mmorpg_persistence.operator_audit` (journal schema version 2), written by the zone's journal writer in a transaction fenced by its grant (`ensure_writer_in`, the stream fence, the standby confirmation) **before** the action, then completed with the outcome. The operator's operation ID is the primary key: a repeat returns the recorded outcome and does not act again; the same ID for another action or target is refused. A failed audit write refuses the intervention but never stops the zone.
- *No SQL against gameplay state*: inspection reads the character store and directory; interventions only enqueue the runtime's own removal or stop the host.

**Ledger anomalies from the receipts.** `ops ledger` reads the committed grant receipts (`mmorpg_persistence.grants`) of the world: totals, the top characters by receipts, world loot granted twice for one creature life, receipts anchored past the journal's committed end, and characters near the admission receipt bound (Atlas 3.2.i1112). No second economy store.

## Compatibility

No command, projection, observation or canonical layout changes; `PROTOCOL_ID` is unchanged. The journal schema moves to version 2 (one new table and grants to `mmorpg_zone_journal`): a deployed world runs `greyhavenctl migrate` before starting this release, as the upgrade runbook already does, and serving hosts refuse the older schema. Migrations now apply in order from any earlier version.

## Not done

No metrics exporter, dashboard or alerting: the status is JSON for the operator and scripts. No release of a character held by another host's zone, and no forced settlement of a transfer: those wait for the zone's host or its restart, which the status and `ops zone` identify. No per-operator identities beyond the named actor: one capability per host.
