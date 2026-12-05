# Hot zone state in memory, the database for cold state

Status: accepted (owner direction 2026-12-04, #1548). Policies `snapshot` and `events` are implemented (step 2 of #1548, over game-server ADR 0018's immediate publication), and `wal` (step 3); the measurement that picks the default follows (step 4). It supersedes, in part, TECH-003, TECH-004 and TECH-005 in [ARCHITECTURE](../ARCHITECTURE.md), Atlas 3.2.1 and 3.3.5, and [ADR 0022](0022-batched-durable-commits.md). Atlas 3.3.i1548 records the decision, 3.3.i1548-2 the open choice of default crash-loss policy.

## Context

Owner, 2026-12-04: "The database should be for persisting state that will be relevant at some unknown time, like a logged-out user, not something we need next frame or next second." On crash loss: "Test out the options. I really think that we don't have to be so strict, because it is just a game after all."

Today a durable zone commits its accepted-input journal, every changed character and every reward receipt to PostgreSQL in pipelined batches, up to about once a second (ADR 0022 over game-server ADR 0016/0017). Players see only committed ticks; claims and logouts wait for the commit that carries them. The 2026-12-04 load runs (#1359, PR #1544, `docs/reviews/capacity/`) measured the cost:

- acknowledgement latency follows database latency and misses the 250 ms target from 3 ms one-way;
- the retained journal sits near its limit;
- recovery from that journal fails at 64 players (#1545: "recovery replay must end with an authoritative checkpoint", "replay digest diverged");
- seam travel under load fences a zone (#1546: "active character has no storage lease", "unknown player").

## Decision

### Hot and cold state

- **Hot state** is the zone host's memory: the zone simulation, every in-zone character's record, its unpersisted reward grants, sessions and transit state. Ticks, projections, command acknowledgements and claims never wait on the database. The single fenced writer per lease epoch keeps owning all of it.
- **Cold state** is PostgreSQL (and the S3-compatible checkpoint store): what is relevant at some unknown later time. Logged-out characters with their leases, zone handoffs and transfers, reward receipts, periodic zone snapshots, the zone directory and grants. All of it is written through bounded asynchronous work off the tick, in tick order, under the zone's grant fence as today.

### What reaches the database, and when

| Event | Written | Content, in one fenced transaction |
| --- | --- | --- |
| Claim (login, arrival) | at the claim | lease acquire, record and receipts read; the cold read of a logged-out character |
| Logout or session end | after the tick that ended it | final record + its unpersisted grants + lease release |
| Handoff begin / complete / cancel | as today | frozen record + unpersisted grants, then the transfer step (#1139) |
| Snapshot | every `MMORPG_CHECKPOINT_INTERVAL_TICKS` (default 10 s), on suspension and graceful stop | immutable checkpoint uploaded first; then its reference + every in-zone character's latest record and unpersisted grants |
| Key economic event | policy 3 only, after the tick that granted it | the character's current record + the new grants, coalesced per character |

Nothing else is written. The per-batch PostgreSQL journal row and the per-batch write of every changed character leave the hot path; the `mmorpg_persistence.journal` table is no longer appended. A batch's cold steps commit in one transaction, the snapshot's with them when one is due; a batch without any costs no round trip. When the object store refuses a due snapshot the batch's own steps still commit and the next snapshot is tried an interval later. A world saved by an earlier release recovers its retained journal suffix once, as before (ADR 0015's upgrade step still refuses a suffix another release wrote), and its first snapshot removes it. A snapshot advances the stream's position by one, so its immutable object never collides with an earlier one.

### Grants

Grant IDs, receipts and the store's refusal of a repeated receipt are unchanged. What changes is what they are atomic with: a receipt commits in the same transaction as the record that holds its reward (TECH-005's character/receipt atomicity is kept; atomicity with a journal row is dropped). The storage worker keeps each in-zone character's unpersisted grant IDs in memory, collected from the adapter's outbox (ADR 0022) each batch, and every write of that character carries them.

So after a crash or rollback:

- a reward whose record reached the store keeps its receipt; replaying the same reward is refused by the receipt (admission loads it, the store refuses it);
- a reward whose record did not reach the store is lost together with its receipt, and can be earned again exactly once;
- a reward is never granted twice.

### Crash-loss policy

A host setting, `MMORPG_CRASH_LOSS`, selects how much a crash may lose, so the options can be measured side by side on one build:

1. **`wal` — local write-ahead log.** Each batch's accepted-input journal segment, with the storage worker's own facts (unpersisted grants and expected character revisions), is appended to a file on the host's disk (`MMORPG_WAL_DIR`), and synced every `MMORPG_WAL_SYNC_MS`. There are no database round trips. A new segment starts at each committed snapshot; the old one is deleted after that commit. Frames carry a length and a checksum; a torn tail is truncated at the last whole frame. Recovery loads the snapshot and replays the segment deterministically through game-server's recovery interpreter, to the last whole frame. A process crash loses nothing appended; a machine crash loses up to one sync interval. A WAL absent on the restarting machine (the zone moved, or the disk was lost) falls back to policy 2.
2. **`snapshot` — last snapshot only.** A crash rolls the zone and its in-zone characters back to the last snapshot; logouts, handoffs and claims after it stand, because they were written on their own.
3. **`events` — snapshot plus key events.** As 2, and each grant-bearing tick also queues its characters' records and new grants for an immediate asynchronous write, which never blocks a tick. A crash still rolls the world back to the snapshot, but rewards that reached the store stand.

The default is the option the measurement recommends and the owner confirms (Atlas 3.3.i1548-2). Until then the host defaults to `snapshot`.

#### `wal` as built (step 3)

- **Frames and writer.** A frame holds the batch's journal segment (game-server's replay records since the previous batch, as its pipeline hands them over), the batch's sessions, and, for every in-zone character, the store revision the worker holds and the encoded receipts of its unpersisted grants. The worker appends after the batch's cold steps commit, so a frame never names a write the store does not have. A writer thread owns the file and syncs at most `MMORPG_WAL_SYNC_MS` after the first unsynced frame. The worker only queues: a full queue holds it back, and through game-server's uncommitted window the zone; a queue that stays full past `MMORPG_PERSISTENCE_TIMEOUT_MS`, a write or sync failure, or a segment past 1 GiB fences the writer.
- **Segments.** A segment is named by timeline, snapshot position and writer epoch, in `MMORPG_WAL_DIR/<world>/zone-<zone>/`. Starting the next one (synced, with its directory) deletes every other segment of the zone, so a crash between a snapshot's commit and the rotation leaves at most an older segment, which the snapshot covers.
- **Whole ticks.** The live host captures a batch at a tick boundary, but a batch captured as a slow commit lands may also carry inputs accepted after its tick's checkpoint. Replay stops at the last frame that ends on its tick's checkpoint. For the same reason a `wal` snapshot waits for such a batch: the next segment starts right after the snapshot's batch, so the snapshot must hold exactly the inputs that batch carried.
- **Recovery.** Only the segment that follows the stream's current snapshot, written by an earlier epoch of this zone, is replayed, through its last whole frame (a torn tail is truncated). game-server's recovery interpreter checks the replay. Reconciliation then uses the last frame's revisions, not the snapshot's. The store's records are older than the zone's, so the revision alone decides. A character created after the snapshot and never written continues at revision 0. Each continuing character gets back its unpersisted grants, which the next write carries with its record.
- **One writer per epoch.** Every `wal` writer snapshots before it serves, after any replay. Its snapshot holds what the log replayed and moves the stream past the segment the previous writer left. A segment of a writer that a later one superseded therefore follows an older snapshot and is refused. So is a segment from the recovering epoch or a later one, two segments for one snapshot, or a frame of another zone, writer or order. A refused, absent or diverging log leaves the snapshot (policy 2), with an `ops event=wal-refused` or `wal-absent` line. A log that fails to replay is set aside as `*.refused` for diagnosis. A writer whose startup snapshot the object store refuses does not start.

### Recovery

Every policy restores the last committed snapshot through the existing restore path; `wal` then replays its segment. Then the zone is reconciled with the store, character by character, before it serves:

- **Continues** when the store still holds this zone's lease (an earlier epoch), no handoff is pending, and the store holds exactly the revision and record the snapshot wrote for it (or a later write the WAL records). The snapshot's checkpoint reference names every in-zone character's revision after the snapshot's writes (`characters`); a checkpoint written before this ADR names none, and its records must equal the store's instead. The zone's copy is then exactly the store's; its lease passes to the new epoch in the same transaction, and a session continues into reconnect grace as today.
- **Departs without a write** otherwise. The character moved on after the snapshot: it logged out, was handed off, or (policy 3) an event write made the store newer. The zone ends that session at its first tick through its ordinary departure path: the adapter reports it as an expired admission, which the runtime removes and journals, so replay stays deterministic. Until a batch no longer holds it, the storage worker ignores its record and grants. The player's next login is admitted from the store's record and receipts.
- **World loot** taken after the snapshot (a character that logged out took it) has a receipt the rolled-back zone does not know, and another character could take it again. Recovery reads the zone's world-owned receipts for its current creature lives and loads them on a continuing session before the first tick (a world-owned receipt is the zone's, so the adapter accepts it for an active character).

### Invariants kept

- One writer per lease epoch. Every database step stays fenced by the zone grant and the local permit, as today. The WAL is local to one writer and names its epoch and snapshot.
- Fenced, idempotent handoff (ADR 0007): a transfer still freezes its record in the source's transaction before the destination accepts it, and the source keeps authority until then.
- Deterministic simulation: the simulation is unchanged. `wal` recovery replays exactly; `snapshot` and `events` restore an exact earlier state, with no partial replay.
- No reward granted twice (see [Grants](#grants)).
- Logout and handoff persist exactly what the player last had: the final record is taken from the tick that ended the session or froze the character, with every unpersisted grant.

### game-server boundary

game-server ADR 0016 publishes a durable match's tick only after the batch carrying it commits. A new opt-in for durable matches, **immediate publication**, publishes and acknowledges each tick as a non-durable host does. Batches are still handed to the committer in tick order, one in flight, bounded by the uncommitted window, which now bounds memory rather than visibility; a failed commit still fences the writer. The default stays gated, so other consumers are unaffected. This is the one game-server change (its own ADR and PR).

Claims stop waiting for the durable commit of their admission (ADR 0022's per-player claim turns): a claim waits for its lease, the cold read, and for the storage worker to see the next batch with the character live, which costs no database round trip unless that batch has cold steps of its own. A logout waits for its release write.

### Measurement

For each policy, on `scripts/load-capacity.py` with #1496 diagnostics, crowd runs at 16, 64 and 128 players, a `--recovery` crash at each, and a `seam:8` run. Each run records:

- **loss window:** crash tick minus recovered tick, and progress lost per character;
- **latency:** tick and acknowledgement p50/p99;
- **database load:** transactions, rows and bytes per second, from `pg_stat_database` and the operator metrics;
- **recovery:** time from restart to serving;
- **correctness:** recovery success, duplicate receipts (none allowed), character records against the restored zone.

The PR that selects the default reports these numbers here.

**Measured (step 4, 2026-12-05;
[capacity review](../reviews/capacity/README.md#crash-loss-policies-1548-2026-12-05)).** The
policies cost the same on the tick path at 16, 64 and 128 players. A crash 9 s after a snapshot
lost about 9.1 s under `snapshot` and `events`, and nothing under `wal`. Recovery took 2.1–2.3 s,
or 3.2–6.5 s for `wal`, which replays its log and snapshots before it serves. No profile lost or
duplicated progression, and seam travel no longer fences a zone (#1546). Two findings:

- Under sustained commit pressure `wal` can stop replay well short of the kill, at the last
  frame that ends on a whole tick.
- `events` adds database commits only as rewards happen.

The review recommends `events` as the default until the owner's selective WAL (#1548) lands.
The default stays `snapshot` until the owner answers 3.3.i1548-2.

## Not decided

The default policy (Atlas 3.3.i1548-2). Offline progression, automatic failover and moving a WAL between machines are out of scope.

## Consequences

- A crash may lose recent progress, bounded by the policy: about one sync interval (`wal`), one snapshot interval (`snapshot`), or one snapshot interval minus the rewards already written (`events`). Logouts and handoffs are never lost once written.
- Database load scales with logins, logouts, handoffs and snapshots, not with ticks or moving players. A slow database delays those cold steps, never ticks or projections. Past the bounded queue, or after a failed write, the zone fails closed as today.
- The global character query shows in-zone progress as of the last write: the last snapshot, logout, handoff or (policy 3) reward.
- #1545's journal replay is retired for `snapshot` and `events`. `wal` keeps a deterministic replay and must pass the same `--recovery` runs. #1546 is fixed or retired by the reworked handoff path and checked by the seam run.
