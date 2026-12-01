# Persistent-world upgrades

Status: accepted for #1357 (2026-12-01). Amends [ADR 0006](0006-merge-safe-format-identities.md)'s "decoders accept only the current ID; there is no migration" for persisted worlds. The derived identities of ADR 0006 and [ADR 0012](0012-derived-protocol-id.md) stay the only compatibility guards; no counter is added.

## Problem

Any canonical layout or content change rotates the protocol ID or the content revision, and a zone checkpoint or journal written under the old identities no longer loads. A persistent world on the first release after such a change could only keep running the old release, restore a backup, or `reset` into an empty world. #1371 (durable appearance) was the first case on a deployable world: its character records still load, its zone checkpoints do not.

## Decision

Each durable store has one compatibility rule:

| Store | Identity | Across a release change |
| --- | --- | --- |
| Character records | record schema token (`0x8c0e`, `0x1f36`, …) | Read forward: a new schema keeps decoding the older tokens it lists. Admission checks the record against the release's content. |
| Grant receipts | stable grant IDs (world UUID, zone, creature life, quest, …) | Untouched. The world UUID survives every upgrade and reset, so a receipt keeps refusing its reward. |
| PostgreSQL schemas | ordered migrations | `migrate` moves them forward; serving hosts refuse any other version. |
| Zone checkpoint | derived protocol ID + content revision | Converted by the **upgrade step** at a stopped boundary. |
| Zone journal suffix | its checkpoint's identities, one producing release | Replayed only by the release that wrote it; never converted. |
| Clients | protocol ID + content revision | Must equal the world's release. A mismatch names both. |

**The upgrade step** (`MMORPG_PERSISTENCE_MODE=upgrade`, `greyhavenctl upgrade`) runs between `migrate` and the new release's first `start` and never serves. A serving release refuses a checkpoint of other identities and names the step.

- **Boundary.** The zone's writer is retired, its journal ends at its checkpoint, and the checkpoint holds no sessions or bound characters. A graceful stop leaves exactly that. After a crash the producing release runs once more (`retire`, `start`, `stop`) to fold its journal; `greyhavenctl start` refuses to start another release over an unfolded journal. A world with players still in reconnect grace is stopped again once they have left.
- **Layout.** `mmorpg_protocol::PREVIOUS_LAYOUTS` lists the earlier canonical layouts the release reads, keyed by their derived protocol IDs, each a decoder variant into the current shape (the pre-#1371 one reads a player's physique and gives the default look). A change to the canonical layout either keeps every listed layout decoding its committed fixture (`fixtures/persistence/greyhaven-<id>/`) or retires the oldest entry with its fixture. A world saved under a retired layout upgrades through an intermediate release. Commands and player projections are never upgraded.
- **Content.** Unchanged content keeps the whole world. Changed content goes through `ZoneSimulation::carried_from`: the world is built anew from the new content and keeps, by stable ID, its clock, world seed and random streams, every creature's life count (each carried creature stands again as its next life, so no kill reward repeats), the raid and site incident counters, the world's reward receipts, ore-vein regrowth and, while their authored shape is unchanged, its structures, constructions, seals and wards. Bodies, corpses and their loot, projectiles, debris, escorts and a running incident start again as the new content authors them. The step prints what it kept and what it reset.
- **Commit.** The converted world is checked by the shared restore path, written as an immutable content-addressed checkpoint and committed as the stream's next timeline under the same world UUID, through the world reset's commit: fenced by the retired writer, one transaction. A crash before the commit leaves the old timeline and the next attempt uploads the same object; after the commit a repeated run reports nothing to do. Characters, grants and the zone directory are not touched.
- **Content IDs.** Item, quest, creature, area and other content IDs are identities: content never reuses one for something else. A removed item or quest that saved records still hold makes that character's admission fail closed (the record is kept) until the content returns it or a record conversion is written. Quest objectives revised in place are fitted at admission as before (#984).
- **Rollback.** Before `migrate` and `upgrade`, switching `MMORPG_IMAGE` back is a rollback. After them, rollback is restoring the backup taken before the upgrade (play since then is lost), or rolling forward with a fix. The old timeline's checkpoint objects stay in the bucket.

## Not done

No generic event sourcing and no journal conversion: a journal is folded by its own release. No automatic upgrade at start; the step is explicit. No record conversion for removed content IDs. The trusted-LAN handoff host has no upgrade wrapper; the step reads `MMORPG_CHECKPOINT_DIR` when no S3 store is configured.

## Consequences

- An upgrade needs a clean stop with every player gone, which the runbook already starts with (backup, stop).
- A canonical layout change owes one decision: keep the previous layouts decoding their fixtures or retire one. `record_upgrade_fixture` records a new fixture on the release it keeps.
- A content change carries a stopped world forward without a migration by hand; what is in motion restarts as authored, and the step says so.
- Closes the "compatible content for old checkpoints" part of Atlas 7.2.3 for one persistent world.
