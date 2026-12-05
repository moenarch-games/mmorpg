# Hot zone state in memory, the database for cold state

Status: accepted (owner direction 2026-12-04, #1548). Policies `snapshot` and `events` are implemented (step 2 of #1548, over game-server ADR 0018's immediate publication), `wal` (step 3), their measurement (step 4) and the owner's selective local write-ahead log, `selective`, the default since step 5. It supersedes, in part, TECH-003, TECH-004 and TECH-005 in [ARCHITECTURE](../ARCHITECTURE.md), Atlas 3.2.1 and 3.3.5, and [ADR 0022](0022-batched-durable-commits.md). Atlas 3.3.i1548 records the decision, 3.3.i1548-2 asked which crash-loss policy is the default, and 3.3.i1548-3 records the owner's answer, `selective`, as implemented.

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
| Logged outcome | `selective` only, once, when a recovery applies the local log | the character's latest logged record + its grants (+ lease release when its session did not survive) |

Nothing else is written. The per-batch PostgreSQL journal row and the per-batch write of every changed character leave the hot path; the `mmorpg_persistence.journal` table is no longer appended. A batch's cold steps commit in one transaction, the snapshot's with them when one is due; a batch without any costs no round trip. When the object store refuses a due snapshot the batch's own steps still commit and the next snapshot is tried an interval later. A world saved by an earlier release recovers its retained journal suffix once, as before (ADR 0015's upgrade step still refuses a suffix another release wrote), and its first snapshot removes it. A snapshot advances the stream's position by one, so its immutable object never collides with an earlier one.

### Grants

Grant IDs, receipts and the store's refusal of a repeated receipt are unchanged. What changes is what they are atomic with: a receipt commits in the same transaction as the record that holds its reward (TECH-005's character/receipt atomicity is kept; atomicity with a journal row is dropped). The storage worker keeps each in-zone character's unpersisted grant IDs in memory, collected from the adapter's outbox (ADR 0022) each batch, and every write of that character carries them.

So after a crash or rollback:

- a reward whose record reached the store keeps its receipt; replaying the same reward is refused by the receipt (admission loads it, the store refuses it);
- a reward whose record did not reach the store is lost together with its receipt, and can be earned again exactly once;
- a reward is never granted twice.

### Crash-loss policy

A host setting, `MMORPG_CRASH_LOSS`, selects how much a crash may lose, so the options can be measured side by side on one build. The default is **`selective`** (owner decision 2026-12-04, Atlas 3.3.i1548-3; [below](#selective-as-built-step-5)): important outcomes go to a local write-ahead log promptly, transient state periodically, and recovery applies them to a coherent periodic state. The other three stay available, numbered as Atlas 3.3.i1548-2 asked about them:

1. **`wal` — local write-ahead log of every input; a diagnostic baseline since step 5.** Each batch's accepted-input journal segment, with the storage worker's own facts (unpersisted grants and expected character revisions), is appended to a file on the host's disk (`MMORPG_WAL_DIR`), and synced every `MMORPG_WAL_SYNC_MS`. There are no database round trips. A new segment starts at each committed snapshot; the old one is deleted after that commit. Frames carry a length and a checksum; a torn tail is truncated at the last whole frame. Recovery loads the snapshot and replays the segment deterministically through game-server's recovery interpreter, to the last whole frame. A process crash loses nothing appended; a machine crash loses up to one sync interval. A WAL absent on the restarting machine (the zone moved, or the disk was lost) falls back to policy 2.
2. **`snapshot` — last snapshot only.** A crash rolls the zone and its in-zone characters back to the last snapshot; logouts, handoffs and claims after it stand, because they were written on their own.
3. **`events` — snapshot plus key events.** As 2, and each grant-bearing tick also queues its characters' records and new grants for an immediate asynchronous write, which never blocks a tick. A crash still rolls the world back to the snapshot, but rewards that reached the store stand.

Until step 5 the host defaulted to `snapshot`. `selective` and `wal` need `MMORPG_WAL_DIR`; a host whose policy keeps a log and has no directory refuses to start.

#### Production recovery and reusable replay

The owner clarified on 2026-12-04 that MMORPG production crash recovery does **not** need to reconstruct the exact pre-crash ticks: it recovers from a coherent periodic state (the last snapshot) and applies the authoritative durable outcomes logged since, idempotently, and the recovered world may differ from the one that crashed. The simulation stays deterministic and its tests and diagnostics reproducible (ADR 0016's replay slices, the scenario runners, `wal` as a baseline), and game-server keeps its reusable journal, checkpoint and replay for consumers that need exact recovery. What production recovery keeps is economic consistency (no acknowledged durable outcome lost beyond the documented unsynced exposure, none duplicated), lease fencing, handoff and canonical recovery validity.

#### `selective` as built (step 5)

- **What is logged, and when.** After each batch's cold steps the storage worker compares every in-zone character's latest record with the one the log or the store last carried for it (`wal::classify`, `zone-selective-frame` in `.performance/contract.json`):

  | Change | Logged | Fields |
  | --- | --- | --- |
  | durable progress, or a reward grant no frame carried | with the batch that made it | level, experience, copper, inventory, equipment, quests, waystones, discoveries, caches, rares, mastery, depths, appearance; every unwritten grant |
  | transient state only | every `MMORPG_WAL_TRANSIENT_TICKS` (default 300, 5 s) | position, facing, health, resources, cooldowns |
  | presentation | never | not in the record |

  Every field of the record is named in the comparison, so a new one must be classified. An entry carries the character's whole latest record (an important entry also refreshes the position), the session, the store revision the record follows and every grant no write has carried yet, so a character's latest entry carries everything its earlier ones did. A batch with nothing to log appends nothing. Item pickups, loot, vendor purchases and sales, quest progress and rewards are all durable progress; a change that touches two characters in one batch (a future trade) lands in one checksummed frame. World state is not logged: creatures, corpses and ground loot come back as the snapshot had them.
- **Frames and writer.** The same file format, segments and writer thread as `wal`: an outcome frame is `MWAL`, the length, JSON metadata (zone, writer epoch, snapshot position, tick, and per character its session, revision and encoded receipts), the binary records and a SHA-256. A segment follows each committed snapshot and holds frames of one kind; recovery refuses a segment of the other policy, so the policy changes after a graceful stop (whose snapshot leaves an empty segment), not across a crash. The writer syncs at most `MMORPG_WAL_SYNC_MS` (default 100) after the first unsynced frame, off the tick and acknowledgement path, and fences the zone if it fails or stays behind.
- **Durability delay.** An outcome is durable on the host's disk when the sync after its frame ends. Its delay is the time from its tick to then: the batch's wait for the storage worker (immediate publication hands a batch over as the previous one is done; a batch spans one or a few ticks), the worker's own step, and the time from queueing the frame to the end of its sync, which the writer records per frame (`storage.wal.durability` in the operator status: buckets, p50/p99 bounds and maximum). The last part is at most the sync interval plus one `fdatasync`. A killed process loses no frame it queued (the page cache keeps it); a power loss or kernel crash loses the frames of at most one sync interval; a lost disk loses the log, and the zone recovers from its snapshot as under `snapshot`. The log never leaves the host, so it protects nothing against losing the machine.
- **Recovery.** The snapshot is restored as under every policy; nothing is replayed. Each character's latest entry in the segment that follows the snapshot, through its last whole frame, is then written to the store under the recovering epoch's fence, in two steps:
  1. one transaction decides each entry and takes its lease: it applies when no handoff is pending, the store still leases the character to an earlier epoch of this zone and holds exactly the revision the entry follows (or nothing yet, for a character created after the snapshot). Otherwise the store moved on after the entry (a logout, handoff or snapshot wrote a newer record, which carries everything the entry did) and the entry is dropped;
  2. one transaction writes the applying entries' records with their grants, like any write. An entry whose session the restored zone holds keeps its lease; any other is written as a logout and its next login is admitted from the store.

  The revision makes this idempotent: a recovery that dies after step 2 leaves the store one revision on, holding exactly the entry's record under its own epoch's lease, and the next recovery takes that entry as written. The worker then readmits each continuing session from its written record on its restored zone, through recorded host inputs that apply at once (`readmission_input`, as an admission readmits a session: the unit comes back from the record, keeps the receipts the zone held and loads as receipts every personal grant the store holds for the character that the restored world could pay again, as an admission does: the entry's grants and any an earlier mid-session write carried after the snapshot, such as a handoff freeze that was taken back), and rebases the recovery image on the result. The session continues where the log last had the character, while the world around it is the snapshot's. Reconciliation follows as for every policy, and the writer snapshots before it serves, as `wal` does: the snapshot holds the readmitted characters, no later recovery reads the segment again, and a segment of a writer a later one superseded is refused.
- **Economic consistency.** Every write still carries its receipts; a rolled-back creature life or ground item cannot pay a character twice, because the readmitted character holds the receipt and world-owned receipts are loaded on a continuing session ([Recovery](#recovery)). An outcome is lost only when its frame was not synced before a machine-level crash (or the disk was lost), and then together with its receipt, as under `snapshot`. Logout and handoff keep their exact final writes, fencing and idempotency.

#### `wal` as built (step 3)

- **Frames and writer.** A frame holds the batch's journal segment (game-server's replay records since the previous batch, as its pipeline hands them over), the batch's sessions, and, for every in-zone character, the store revision the worker holds and the encoded receipts of its unpersisted grants. The worker appends after the batch's cold steps commit, so a frame never names a write the store does not have. A writer thread owns the file and syncs at most `MMORPG_WAL_SYNC_MS` after the first unsynced frame. The worker only queues: a full queue holds it back, and through game-server's uncommitted window the zone; a queue that stays full past `MMORPG_PERSISTENCE_TIMEOUT_MS`, a write or sync failure, or a segment past 1 GiB fences the writer.
- **Segments.** A segment is named by timeline, snapshot position and writer epoch, in `MMORPG_WAL_DIR/<world>/zone-<zone>/`. Starting the next one (synced, with its directory) deletes every other segment of the zone, so a crash between a snapshot's commit and the rotation leaves at most an older segment, which the snapshot covers.
- **Whole ticks.** The live host captures a batch at a tick boundary, but a batch captured as a slow commit lands may also carry inputs accepted after its tick's checkpoint. Replay stops at the last frame that ends on its tick's checkpoint. For the same reason a `wal` snapshot waits for such a batch: the next segment starts right after the snapshot's batch, so the snapshot must hold exactly the inputs that batch carried.
- **Recovery.** Only the segment that follows the stream's current snapshot, written by an earlier epoch of this zone, is replayed, through its last whole frame (a torn tail is truncated). game-server's recovery interpreter checks the replay. Reconciliation then uses the last frame's revisions, not the snapshot's. The store's records are older than the zone's, so the revision alone decides. A character created after the snapshot and never written continues at revision 0. Each continuing character gets back its unpersisted grants, which the next write carries with its record.
- **One writer per epoch.** Every `wal` writer snapshots before it serves, after any replay. Its snapshot holds what the log replayed and moves the stream past the segment the previous writer left. A segment of a writer that a later one superseded therefore follows an older snapshot and is refused. So is a segment from the recovering epoch or a later one, two segments for one snapshot, or a frame of another zone, writer or order. A refused, absent or diverging log leaves the snapshot (policy 2), with an `ops event=wal-refused` or `wal-absent` line. A log that fails to replay is set aside as `*.refused` for diagnosis. A writer whose startup snapshot the object store refuses does not start.

### Recovery

Every policy restores the last committed snapshot through the existing restore path; `wal` then replays its segment, and `selective` writes its logged outcomes to the store and readmits their sessions from them ([above](#selective-as-built-step-5)). Then the zone is reconciled with the store, character by character, before it serves:

- **Continues** when the store still holds this zone's lease (an earlier epoch), no handoff is pending, and the store holds exactly the revision and record the snapshot wrote for it (or a later write the WAL records, or, under `selective`, the outcome recovery has just written and readmitted it from under this epoch's lease). The snapshot's checkpoint reference names every in-zone character's revision after the snapshot's writes (`characters`); a checkpoint written before this ADR names none, and its records must equal the store's instead. The zone's copy is then exactly the store's; its lease passes to the new epoch in the same transaction, and a session continues into reconnect grace as today.
- **Departs without a write** otherwise. The character moved on after the snapshot: it logged out, was handed off, or (policy 3) an event write made the store newer. The zone ends that session at its first tick through its ordinary departure path: the adapter reports it as an expired admission, which the runtime removes and journals, so replay stays deterministic. Until a batch no longer holds it, the storage worker ignores its record and grants. The player's next login is admitted from the store's record and receipts.
- **World loot** taken after the snapshot (a character that logged out took it) has a receipt the rolled-back zone does not know, and another character could take it again. Recovery reads the zone's world-owned receipts for its current creature lives and loads them on a continuing session before the first tick (a world-owned receipt is the zone's, so the adapter accepts it for an active character).

### Invariants kept

- One writer per lease epoch. Every database step stays fenced by the zone grant and the local permit, as today. The WAL is local to one writer and names its epoch and snapshot.
- Fenced, idempotent handoff (ADR 0007): a transfer still freezes its record in the source's transaction before the destination accepts it, and the source keeps authority until then.
- Deterministic simulation: the simulation is unchanged. `wal` recovery replays exactly; `snapshot` and `events` restore an exact earlier state, with no partial replay; `selective` restores the snapshot, readmits the sessions its outcomes continue at a tick boundary, and rebases the recovery image on the result, so recovery stays canonical and a later replay starts from that image. Exact replay of the crashed ticks is not a production requirement ([above](#production-recovery-and-reusable-replay)).
- No reward granted twice (see [Grants](#grants)), and under `selective` no logged outcome written twice: its revision decides.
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

The review recommended `events` as the default until the owner's selective WAL (#1548) landed.
The default stayed `snapshot` until the owner answered 3.3.i1548-2.

**Measured (step 5, 2026-12-05;
[capacity review](../reviews/capacity/README.md#selective-local-wal-1548-step-5-2026-12-05)).**
With a crash 9 s after a snapshot at 16, 64 and 128 players, `selective` wrote 3, 40 and 109
characters' latest outcomes once and continued every session; no bot saw progress go back and
831 profiles checked across the four policies held no lost or duplicated progression. The
recovered positions were 1.5–4.0 s old (the transient interval is 5 s); the world itself came
back at the snapshot. A frame was durable at most 102–103 ms after its queueing (sync interval
plus a ≤ 2.7 ms `fdatasync`), about 150 ms after its tick. `selective` wrote 0.7–9.8 KiB/s with a
sync every 1.7–3.3 s (`wal`: 258–1797 KiB/s, 8–16 syncs/s), added no database commits, cost the
tick path nothing measurable and recovered in 2.7–3.0 s (`snapshot` 2.1–2.3 s, `wal` 4.4–5.1 s).
Seam travel held (561 handoffs, no fence). `selective` is the default.

## Not decided

Offline progression, automatic failover and moving a WAL between machines are out of scope. The snapshot interval stays 10 s, the sync interval 100 ms and the transient interval 5 s; they change only on new measurement.

## Consequences

- A crash may lose recent progress, bounded by the policy: under `selective`, outcomes the log had not synced (about 150 ms on a quiet disk; nothing for a killed process) and up to one transient interval of position and other transient state, while the world returns to the last snapshot; about one sync interval (`wal`), one snapshot interval (`snapshot`), or one snapshot interval minus the rewards already written (`events`). A lost disk loses the local log: `selective` and `wal` then recover as `snapshot` does. Logouts and handoffs are never lost once written.
- Database load scales with logins, logouts, handoffs and snapshots, not with ticks or moving players. A slow database delays those cold steps, never ticks or projections. Past the bounded queue, or after a failed write, the zone fails closed as today.
- The global character query shows in-zone progress as of the last write: the last snapshot, logout, handoff, (policy 3) reward or (`selective`) recovery.
- #1545's journal replay is retired for `selective`, `snapshot` and `events`. `wal` keeps a deterministic replay as a diagnostic baseline.
- #1496's replay slices no longer read a database journal. Under `MMORPG_DIAGNOSTICS_REPLAY=1` only, each zone's storage worker keeps a bounded in-memory record of the accepted inputs since a recent batch baseline, whatever the policy, and a capture's slice is that record (#1583, [diagnostics](../DIAGNOSTICS.md#replay-slices)). Full-input recording stays opt-in and diagnostics-only: it is never stored and recovery never reads it. Without it a capture says it carries no replayable inputs. #1546 is fixed by the reworked handoff path and checked by the seam run.
