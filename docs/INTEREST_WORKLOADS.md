# Interest projection workloads

Core uses an XZ spatial index to discover candidate units before applying the inclusive 4,500-unit (45 m) distance rule and the deterministic priority cap. The live server publishes through `ZoneSimulation::snapshot_for_player`, so it uses the index automatically. `project_for_player` returns the same snapshot with deterministic query counters for workload analysis.

Cells are one interest radius wide. Each query visits nine neighboring cells and checks exact distance. The relevant units are then ordered viewer first, its target next, then by ascending `(squared XZ distance, kind, id)`, and the first `MAX_VISIBLE_ENTITIES` (64) are kept. The protocol then packs as many of them as fit one datagram in that order ([PROTOCOL.md](PROTOCOL.md#datagram-byte-budget)). Negative coordinates use floor division; cell arithmetic and distance arithmetic cannot overflow at the supported integer coordinate limits. Height does not affect the visibility policy. This remains relevance filtering, not line of sight or stealth authorization.

The derived index stores unit references (players, living creatures, corpses and NPCs) in occupied cells and a unit-to-cell membership map. Admission, removal, despawns, respawns and released spirits update it immediately. After a successful physics step, core reads authoritative physics positions of players and living creatures and changes bucket memberships only when a unit's cell changes, including collision corrections. Creature aggro and assist searches use the same index. Recovery reconstructs it from canonical state. Index contents and work counters never enter checkpoints, replay hashes, or the wire format.

## Reproduce

```sh
cargo test -p mmorpg-core --test zone --locked interest::
```

Dense crowds still cost quadratic candidate discovery; the cap bounds output, not discovery (`publish-dense-hub` in the table below).

## Regression evidence

The core gate compares indexed and exhaustive results across inclusive radius edges, diagonal edges, vertical separation, negative cells, extreme coordinates, a fixed scattered layout, dense layouts beyond the cap, movement across cells, collision resolution, failed physics steps, admission, removal and checkpoint recovery. The protocol gate runs the shared exhaustive reference and indexed projection through deterministic multi-tick sequences and compares complete snapshots after each transition; players running on content without walls stay encodable because the world limits stop them. It also asserts exact sparse/dense query work and membership maintenance counts without wall-clock thresholds. Stable ordering, acknowledgements, content revisions and read-only query behavior are checked alongside visibility.

## Operation scaling contracts (#138)

`.performance/contract.json` (schema 2) declares the zone's natural operations, the dimensions they scale with and deterministic growth bounds; `coding-tooling performance work --root . --json` checks them against counters that `scripts/operation-work.py` collects from the `operation_work` example of `mmorpg-protocol` the `creature_tick_work` example of `mmorpg-core` and the `foundation_work` and `blocked_walk_work` examples of `sim-foundation` (the `performance:work` capability). Every sampled projection is also compared with the exhaustive visibility oracle, so a smaller count can never come from a wrong answer. Wall-clock time plays no part in these bounds; they run on every PR and merge-queue run that changes Rust or browser code (#1256).

| Operation | Dimensions | Bound |
| --- | --- | --- |
| `project-one-viewer` | zone population, local neighbourhood | exact distance tests constant in population and linear in local; visible records and built entity records at most 64; one zone-view build; no sheet built for an unchanged viewer |
| `publish-sparse` | recipients at a fixed density (21-player clusters three cells apart) | total exact distance tests linear in recipients; built entity records one per shown unit for the whole round (#1883); one zone-view build per tick for every recipient; no sheet built for unchanged viewers |
| `publish-dense-hub` | recipients in one interest radius | the largest recipient's tests linear in recipients (total work is honestly quadratic); at most 64 visible and 64 built entity records per recipient, and over the round one built record per shown unit, shared by its viewers (#1883), and at most 64 units put in priority order, the crowd beyond them only split off (#1871); the round reads each unit's position once, not once per recipient (#1877); one zone-view build per tick; no sheet built for unchanged viewers |
| `tick-maintenance` | stationary population, players crossing a cell boundary | no full index rebuild; bucket writes constant in population and linear in movers; position re-reads linear |
| `creature-tick` | creatures asleep far from the player, creatures fighting it | creature visits constant in sleepers and linear in fighters; no interest query allocates; warm-tick heap allocations constant in sleepers (#1086, from `mmorpg-core`'s `creature_tick_work` example; see [combat workloads](COMBAT_WORKLOADS.md)) |
| `grounded-reads` | units standing still, steady ticks | no support cast on a steady tick (each read answers from the move's own support test); on a tick whose platform rose after the moves, one cast per unit beside the platform and one platform support cast for each of them, none for the units out of its reach (#1148, #1869, from `sim-foundation`'s `foundation_work` example) |
| `blocked-walk` | walkers pressed against a wall, running into it | no exact shape test and no character cast on a steady tick: the engine answers a blocked move from the last one's outcome while nothing near it changed (#1873, physics-engine#635, from `sim-foundation`'s `blocked_walk_work` example with the engine's work counters) |
| `mover-pairs` | walking units at a fixed density, asleep units away from them | slide-around examines each walker's own and neighbouring cells' movers only: linear in walkers (at most 9 each in the samples; 512 walkers, one per cell, examine 4,324 bodies where the full scan examined 262,144), constant in sleepers (#1149, from `sim-foundation`'s `foundation_work` example) |
| `deferred-reward-drain` | deferred zone payouts waiting (#1112) | entries visited and paid constant in the backlog, at most the tick's grant bound (16 in the samples); an empty backlog visits none |
| `incident-receipt-expiry` | players holding receipts, content receipts each holds (#1128) | on the tick that ends an incident, one visit per player plus one per expired receipt: linear in players, constant in the content receipts they hold; a tick that ends no incident visits none |

Publication work (#1056) is sampled the way the zone host publishes: every recipient is published to, acknowledges, and after one tick is published to again with its sheet encodings held. A projection tests candidates by position first and builds entity records only for the relevant units inside the priority cap. The projections of one round share those records (#1883): a unit's record, a player's look and an NPC's place are built for the first viewer that shows them and kept in a `PublicationRound` until the zone changes (the zone host reaches its zone mutably only through a wrapper that ends the round), and each viewer sets only its own flags on the shared record (targets you, hostile, tapped by another, lootable, departed for you). The doors, damaged pieces and spent veins every viewer sees are built once per tick and shared. The bag, quest, world and waystone sheets carry stamps of the core state they come from (`Revisioned` values take a fresh process-unique stamp on every mutable access), so `project_for_publish` leaves out a sheet whose stamp the publisher's `SheetEncodingCache` already holds and the encoder sends its cached bytes without encoding or hashing them again. The loot, ability, party and boss loot sheets follow per-tick combat state and are still built every tick. Each warm publication is compared byte for byte with a cold pack of the complete projection. Heap allocations per publication are not counted yet: a counting allocator needs the workspace's `unsafe_code` lint relaxed for one test binary (#1068).

The checks hold at the declared scale points only; they are executable architectural budgets, not a proof of asymptotic complexity. Physics work is counted by the zone's physics step statistics (`StepStats`).

The client presentation has its own operations in the same contract: see [presentation workloads](PRESENTATION_WORKLOADS.md) (#645).

## Runtime budgets (#1256)

Beside the deterministic bounds, `.performance/runtime.json` budgets wall-clock runtime of named scenarios (owner decision, Atlas 7.1.i1256). Its `native` section times the `runtime_scenarios` example of `mmorpg-protocol` in release: Greyhaven zone ticks with 16, 64 and 256 running players, and one publication round (every viewer projected and encoded) at 256, as p50/p95 milliseconds. A value above its absolute ceiling is an error; one worse than main's latest baseline by more than the section's `warnRatio` is a warning only. Timings never decide correctness.

Hosted runners come in a faster and a slower class, so a ceiling crossed on a slow runner is judged against main on that same runner (Atlas 7.1.i1686, #1686). With `--same-runner-base REV`, a crossed ceiling builds `REV`'s example in a temporary git worktree (sharing the target directory) and runs it interleaved with the change (`--rounds` pairs, 2 by default); each side's median decides. The breach is an error only when the change is worse than `REV` by more than `warnRatio`; a breach `REV` shares is a warning naming the slower runner. Without a same-runner measurement a breach stays an error. `scripts/test_runtime_budget.py` tests the decision.

```sh
python3 scripts/runtime_budget.py native --out artifacts/runtime/native.json     # measure and check the ceilings
python3 scripts/runtime_budget.py native --baseline <main's native.json>          # also warn on regressions
python3 scripts/runtime_budget.py native --same-runner-base origin/main           # judge a breach against main on this machine
python3 -m unittest scripts/test_runtime_budget.py                                # the decision's unit tests
```

CI runs it in the `runtime-budgets` job of `.github/workflows/validate.yml` wherever the work contract runs; each push to `main` measures the baseline and stores it as a cache entry that later PR and merge-queue runs restore. PR and merge-queue runs pass their base commit (the PR's base, or the merge queue's base commit) as `--same-runner-base`, so the extra build and runs happen only when a ceiling is crossed; main's own pushes still fail on a breach. The ceilings leave several times the headroom over a 2026-11-27 measurement (Ryzen 7 5700X: tick p95 0.33, 0.83 and 4.1 ms; publication p95 8.0 ms) so hosted-runner noise never fails a run; the 256-player tick stays within one 60 Hz tick.
