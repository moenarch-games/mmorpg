# Batched durable commits in the MMORPG host

Status: implemented for #1449 (2026-12-02), over game-server's pipelined group commit (its ADR 0016) and separate checkpoint snapshot limit (its ADR 0017).

## Context

A durable zone committed every tick before running the next, so its tick rate was 1 / (simulate + commit). game-server now keeps a zone ticking while one commit is in flight: the next commit carries every tick since, with the canonical snapshot of its last tick, and players receive only committed ticks. Several parts of this host assumed one tick per commit:

- the PostgreSQL journal accepted a row only for `last_tick + 1`, and recovery required one row per tick;
- the storage worker read reward grants and departures from the committed tick's snapshot, but the zone's reward history keeps only the current tick's grants, and a session that ends takes its body and parked record out of the zone;
- a projection carries only the current tick's events and heard chat, so a tick that is never published would lose them.

## Decision

**Journal rows end batches.** A row stores the batch's last tick and covers the ticks after the previous row's. Commit refuses a row at or before the stream's last tick; recovery checks positions, digests and strictly increasing ticks within the stream's cursor, and never more rows than ticks. Single-tick rows written before stay valid, and no schema changes.

**A durable outbox in the character checkpoint.** The adapter keeps, as canonical adapter state, the recent reward grants to durable characters (with the character they went to) and the departures: a session that ended (its final record and park-time grants) and a character frozen for a transfer (its record as it froze, in this zone). Each entry is stamped with the first tick whose snapshot carries it and kept for `OUTBOX_TICKS` (11 s). The `MMOC` character checkpoint gains version 3, which appends the outbox and is written only while it holds anything; versions 1 and 2 still decode, so existing checkpoints and fixtures are unchanged. Replay rebuilds the outbox exactly, and restore reads it back.

The storage worker commits the outbox entries after the tick it last committed: each grant once, with its character's write; an ended session as a parked one (released with the record it left with); a character frozen in the batch writes its frozen record with any grants or creation receipt before its handoff begins (a begin in the same batch waits one batch, since the store refuses a record write once a handoff is pending). A batch spanning more ticks than the outbox keeps fails closed. `MMORPG_MAX_UNCOMMITTED_MS` (default 1000, owner decision 2026-12-02) is therefore capped at 10 s; 0 keeps strictly serial commits. A world upgrade accepts a checkpoint whose envelope binds no character and holds only an outbox: its facts are already committed.

**Feedback reaches the next projection.** Before a tick advances, the adapter keeps the events and chat lines of each player the tick was not projected for; the player's next projection carries them first, filtered by what it shows, within the protocol's per-projection bounds, keeping the rest for the following one. This is transport state like the sheet encodings: not canonical, not replayed. A host that publishes every tick keeps nothing.

**Claims and logouts wait for durability side by side.** The character control used to hold one turn per zone for a claim or logout until its admission or release was durable, about two commits, so joins and logouts queued one at a time and timed out at the 5 s control deadline whenever the disk was slow. A turn is now per player (one player's requests still run in order, durability wait included). Different players' requests run at once: the runtime lock orders their inputs, which the journal records, so replay is unchanged; the zone's storage worker orders their leases, and the handoff characters' lock their arrivals. Claims queued at the worker together acquire their leases in one fenced transaction with one standby confirmation (in character order, at most 64); a group with a repeated character or player, or one the store refuses as a whole, falls back to one claim at a time with exactly the answers it would have given, and a failed or unconfirmed group commit fails every claim in it, as one would have failed alone. Logouts already release in the tick's commit, so a wave of them shares one. Leases stay exclusive and are acquired durably before any admission input, grants still commit exactly once, and nothing is acknowledged before it is durable. The standby confirmation polls from 1 ms, doubling to 10 ms, instead of every 10 ms. A recovered writer's next checkpoint is due one interval after the last published one rather than after the recovered tick: with commits landing every tick, the old clock let the journal reach its 900-batch limit before the next checkpoint pruned it.

**Settings.** `MMORPG_MAX_UNCOMMITTED_MS` and `MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES` (default 8 MiB, at most 64 MiB) are read with the other host limits before any grant and passed through by `greyhavenctl`.

## Consequences

A slow disk raises acknowledgement and publication latency up to the window instead of lowering the tick rate; past the window the world waits for storage as before. Recovery still resumes at exactly the last committed tick, one writer per epoch and the grant fence are unchanged, and every grant still commits exactly once. Operator metrics keep their meaning: `commits` counts batches, `lagTicks` up to the window is normal. Checkpoints grow by the outbox for 11 s after grants or departures.
