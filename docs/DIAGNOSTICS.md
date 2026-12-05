# Playtest diagnostics and incident capture

A durable Greyhaven host can record a bounded, numeric history of its own work and write an incident bundle on a manual mark or a sustained anomaly, so a slow playtest leaves evidence a coding agent can read without anyone assembling logs (#1496). It is opt-in, off the tick and changes no gameplay: authority, determinism, replay, the wire and storage formats stay as they are.

## Turn it on

Set one variable on a durable host (`MMORPG_PERSISTENCE_MODE=bootstrap|recover`, or the trusted-LAN handoff host); other host modes refuse it:

```sh
MMORPG_DIAGNOSTICS_DIR=/var/lib/mmorpg/diagnostics   # created 0700; one incident-NNN-<trigger>/ per capture
MMORPG_DIAGNOSTICS_AUTO=0          # optional: manual marks only (default 1: also capture sustained anomalies)
MMORPG_DIAGNOSTICS_CPU_STACKS=0    # optional: never start perf after a trigger (default 1, where the kernel permits)
MMORPG_DIAGNOSTICS_SCENARIO=crowd:16@contention=1   # optional: the workload, a short token, for the reproduction
MMORPG_DIAGNOSTICS_REPLAY=1        # optional, off by default: private replay slices of each capture (see Reproduction)
```

For a local playtest under load, `scripts/load-capacity.py --diagnostics` sets these on every host it starts (the run's `--runs` spec becomes the scenario) and keeps the bundles in `OUT/<host>-diagnostics/`:

```sh
scripts/load-capacity.py --memory-max 8G --out ../load-out --diagnostics --runs crowd:16@seconds=100 --runs crowd:16@contention=1,seconds=100
```

## Mark an incident

While playing, mark the moment something felt wrong through the host's operator control (`MMORPG_OPERATOR_DIR`, [ADR 0016](adr/0016-operator-visibility-and-administration.md)) on the host's machine:

```sh
mmorpg-zone-host --operator "$MMORPG_OPERATOR_DIR" mark                 # or: mark rubber-banding-at-the-bridge
mmorpg-zone-host --operator "$MMORPG_OPERATOR_DIR" status               # "diagnostics": the last window, incidents written, quotas left
```

`greyhavenctl ops mark` passes the same command to a deployed host that runs with `MMORPG_DIAGNOSTICS_DIR`. A label is a token of at most 64 letters, digits or `:@=,._+-`, never free text. The answer says whether the capture started; the bundle is written about five seconds later (the post-trigger period), and the host's log names it (`diagnostics: wrote …`).

## What it records

One worker thread samples once a second:

| Source | Numbers |
| --- | --- |
| game-server's runtime measurements (game-server#111) | per timing: count, elapsed total and max, thread CPU where measured — simulation tick, canonical snapshot, player projection, command, admission, reconnect, scheduler lag, runtime lock wait and hold, snapshot encoding and publication, transport enqueue, checkpoint and journal capture, commit elapsed, queue age and backpressure; missed deadlines, lagged publications, dropped enqueues, durable failures; uncommitted ticks and snapshot backlog |
| the zones (`diagnostics::ZoneDiagnostics`) | ticks, players, creature AI evaluations and visits, physics moving bodies and mover pairs, combat (player swings and casts advanced, projectiles advanced, damage applications), interest query allocations, projections, interest candidates, peak local density (most units one projection found in its radius), entity records, encoded projection bytes |
| the process (runtime-profiler#164) | process and per-thread CPU ticks, RSS and its kernel high-water mark |

game-server's timings are the host's aggregate over its zones; the zone counters add the zones together. Elapsed time includes waiting; the CPU figure is the measuring thread's own time, so a timing with elapsed time far above its CPU was waiting (storage, a lock, scheduling), and one measured as elapsed only is an await.

The combat counters are `mmorpg_core::ZoneTickWork` fields the swing, cast, projectile and damage steps add to, like the AI and interest ones. The zone adds its counters with 11 relaxed atomic updates per tick and 5 per player projection (`zone-diagnostics-tick` in `.performance/contract.json`); everything else runs on the worker. Without `MMORPG_DIAGNOSTICS_DIR` the adapter holds no recorder and does nothing.

## When it captures

Automatically when one of these advisory rules breaks in 3 sampled seconds in a row (`diagnostics::incident::ANOMALY_RULES`):

| Rule | Threshold |
| --- | --- |
| `missed-deadlines` | at least 10 % of the second's ticks started a full period late |
| `slow-tick` | a simulation tick took longer than one tick period (1/60 s) |
| `slow-commit` | a durable commit took 250 ms or more, or ticks waited 100 ms or more on commits |
| `stalled` | players are present but no tick completed |

The thresholds are this project's advisory choices for spotting a playtest worth reading, not gates. Bounds: one capture at a time, 10 s between any two captures, 120 s between automatic ones, at most 3 automatic and 10 manual bundles per host process; each runtime-profiler artifact is capped at 4 MiB (one bundle measured 0.1–0.4 MB).

## The bundle

```
incident-002-manual/
  summary.json               mmorpg/incident-summary/v1: what an agent reads first
  profile/                   runtime-profiler's immutable live bundle (manifest, live-capture.json, hotspots.json, …)
  evidence-reference.json    agent.evidence/v1 reference to profile/
replay-private/             only with MMORPG_DIAGNOSTICS_REPLAY=1: incident-002-manual-zone-1.slice per zone (0600), never inside a bundle
```

`summary.json` holds the trigger (manual or automatic, the broken rules, the label, monotonic and wall-clock time for correlating with scenario markers), the build (commit, protocol ID, content revision, profile), the configuration and thresholds, the last 128 sampled seconds, the worker's own cost per sample, the attribution, the reproduction and the collectors that are unavailable. The attribution compares the incident (the trigger's sustained windows and the post-trigger period) with ordinary earlier seconds (no rule broken, zones ticking, at least ten seconds before) and ranks the timings that grew, with their CPU share and the workload beside them (players, density, creature AI, mover pairs, damage applications, player swings and casts, projection bytes). Its verdict says `clean` when no rule broke, and `uncertain` when there is no ordinary baseline or nothing grew by 5 ms per second.

`profile/live-capture.json` keeps 120 pre-trigger and the post-trigger windows of 16 of the numbers above (`summary.json` names them in `profile.counters`) plus process and thread CPU. After a trigger runtime-profiler starts `perf` for the post-trigger period and symbolizes its hotspots (`summary.json`'s `profile.topHotspots`); where the kernel refuses (`kernel.perf_event_paranoid` above 2 without `CAP_PERFMON`) it records `permission-denied`. Stacks from before a trigger are never available.

To compare a fix, run the same scenario before and after and compare the two summaries' windows and attribution; `runtime-profiler validate --bundle profile` checks a bundle's integrity.

## Reproduction

The summary separates what replays from what does not:

- **Deterministic.** Each zone's epoch and committed tick at the trigger. Since ADR 0023 the world's database keeps no journal of commands: recovery restores the last snapshot and what the crash-loss policy logs locally after it, not the inputs that led there. Only with `MMORPG_DIAGNOSTICS_REPLAY=1` does a host record each zone's accepted inputs for a bounded slice (below); `reproduction.deterministic.slices` then names each slice by file, tick range, records, size and SHA-256, and says whether it carries replayable inputs (`replayableInputs`). Without it the summary says the capture carries none.
- **External conditions.** Disk, network and CPU contention are not replayed. The summary records what was observed (commit and backpressure times, scheduler lag, process CPU and RSS) and, for a load-capacity run, the scenario and its injected conditions (`contention=1`, `delay`, `loss`) as the command to repeat it.

### Replay slices

Only for a locally authorized playtest, whose players agreed to it: `MMORPG_DIAGNOSTICS_REPLAY=1` makes each capture write, at the end of its post-trigger period, every zone's recent simulation as `replay-private/incident-NNN-<trigger>-zone-Z.slice` (a host that begins to stop first takes it then). The store keeps no journal since ADR 0023, so with this setting each zone's storage worker records one in memory (#1583), whatever the crash-loss policy (`selective`, `snapshot`, `events` or `wal`): it appends every committed batch's journal segment, game-server's own `ReplayLog` records of every admission, command, host input and removal with the canonical checkpoint or digest the runtime recorded after each tick, to a baseline taken from a batch's checkpoint. It starts at the first batch that ends on its tick and keeps whole ticks only (a batch captured mid-tick waits for the next). It is bounded by `RECORDER_BYTES` (16 MiB, a quarter of the 64 MiB slice cap): once the record holds 8 MiB of journal after its baseline it takes that whole tick's checkpoint as a second baseline, and once the second holds 8 MiB of journal itself it replaces the first (and the next starts at once), so a slice always reaches back at least 8 MiB of journal (or to where recording started), however large one batch is, and holds at most a baseline, 16 MiB and two batches. A baseline over 8 MiB is refused: the zone then records nothing until its checkpoint fits, and the slice summary gives `replayableInputs: false` with the `reason`; one tick's journal over 16 MiB restarts the record likewise. A slice so stays below 56 MiB, and a zone's record below two baselines, 24 MiB and four batches. Recording runs on the storage worker after the batch's cold steps, never the tick, writes nothing to disk and never fails the zone (a failure restarts the record); its work is `zone-replay-recording` in `.performance/contract.json`. The capture reads it once, read-only. Without the setting the worker records nothing, and a slice would hold only the last batch's baseline.

```sh
mmorpg-zone-host --replay "$MMORPG_DIAGNOSTICS_DIR/replay-private/incident-001-manual-zone-1.slice"
```

replays it with game-server's `verify_replay` on a fresh adapter of the zone, the interpreter recovery uses, and prints the tick range, records and checkpoints verified and the final canonical state hash. Every per-tick checkpoint must match the live zone's, so `"sameCanonicalState": true` means the replay ended in the state the host had; a slice from another protocol or content revision is refused (replay it with the incident's build). It reproduces the simulation's work only, never the disk, network or CPU contention the incident ran under: repeat those with the scenario's injected conditions and compare summaries.

A slice is private by default: 0600 in the 0700 diagnostics directory, never inside a bundle or uploaded. It holds no sessions, reconnect tokens, account identity, character names, addresses, paths or logs (those live in the recovery image and the world's storage, never in a journal segment). It does hold opaque character IDs, character records, commands and any chat said during the slice, since the canonical state it proves depends on them. Moving one off the host is an explicit export:

```sh
mmorpg-zone-host --replay-export SLICE OUT [--include-chat]
```

It replays the slice first, refuses one with said or yelled chat (commands, or lines in its snapshots) unless `--include-chat` is given because every speaker agreed, writes `OUT` as a new 0600 file and prints a `mmorpg/replay-slice-export/v1` manifest of what it holds (players, admissions, commands, host inputs, chat, checkpoints) and what it never holds.

## Privacy and retention

The bundles hold only numbers, fixed names, zone ids, epochs, ticks, build identities, validated labels and replay slice references: no player, character or account identity, chat, commands, payloads, replay data, paths, credentials or logs. Replay slices are opt-in, separate and private (above). runtime-profiler keeps command lines, environment values, process names, raw perf data and paths out of its bundle. The directory is 0700 and bundles stay on the host's machine until someone copies them; nothing is uploaded. Delete the directory to discard them; a host never deletes or rotates bundles itself, the quotas bound how many one process writes.

## Unsupported

Heap and lock profiles (runtime-profiler reports them unsupported); allocation volume (RSS only); CPU stacks before a trigger; client frame time and input latency (this is the host's view; the browser's are `scripts/profile-browser.py`); wire bandwidth (projection bytes are counted before transport framing); per-zone game-server timings (the windows aggregate the host's zones).

A capture still in its post-trigger period when the host stops gracefully (SIGTERM, an operator drain) is finished and written first: its replay slices are taken as the host begins to stop, while the zones still serve, and the host waits up to the rest of the 5 s period plus 10 s for the bundle. A crash or `SIGKILL` still loses it.

A slice reaches back only as far as the record's bound: an incident older than about 8 MiB of journal before the end of its capture (minutes on a small zone, less on a busy one) falls out of it; mark promptly. The record starts with the host, so inputs before it are not in it either.

## Playtest evidence (2026-12-04)

`scripts/load-capacity.py --memory-max 8G --diagnostics --runs crowd:16@seconds=100 --runs crowd:16@contention=1,seconds=100` on one AMD Ryzen 7 5700X (shared with other work; release build, PostgreSQL 17 primary + standby and RustFS from `deploy/greyhaven/compose.yaml`), each run marked with `--operator … mark` about 65 s after its host started:

| Run | Bundle | Trigger | Verdict | Anomalous windows | Top timings (baseline → incident, ms/s) |
| --- | --- | --- | --- | --- | --- |
| crowd 16 | `incident-001-manual` | mark `steady-state-normal` | clean | 0 of 10 | SnapshotEncoding 2.6 → 2.7 (CPU share 0.73) |
| crowd 16, `contention=1` | `incident-001-automatic` | `slow-commit` at 6 s | uncertain: no ordinary baseline | 6 of 9 | CommitElapsed 930, SchedulerLag 424, CommitBackpressure 191 (elapsed only) |
| crowd 16, `contention=1` | `incident-002-manual` | mark `steady-state-contention` | SchedulerLag grew most, elapsed only (waiting) | 9 of 10 | SchedulerLag 57 → 416, CommitElapsed 759 → 1057, CommitBackpressure 0 → 186 |

The contention bundles attribute the slow ticks to waiting on durable commits (backpressure and the scheduler lag it causes, no CPU), the normal one finds nothing; zone tick counts and game-server's agree (60 per second in steady state). An earlier run on the busier machine also captured a real startup incident without contention: while 16 bots claimed their characters, commits took 0.5–3.3 s and ticks stalled for seconds (`stalled`, `slow-commit`). Bundles were 0.09–0.37 MB. The worker's sample cost was 0.6–0.7 ms median and 1.1–1.8 ms max per one-second sample (about 0.07 % of one core); the host's RSS was within 10 MiB of a run without diagnostics, and run-to-run tick rates were dominated by the machine's storage noise (the run without diagnostics was the slow one), so end-to-end overhead is below what this machine can resolve. `perf` was refused (`kernel.perf_event_paranoid=4`), recorded as `permission-denied`; no CPU stacks were collected. A scan of the bundles found no bot character names, host names, addresses, paths or credentials.

### Replay slices and the stop flush (2026-12-04)

`scripts/load-capacity.py --memory-max 6G --diagnostics --host-env MMORPG_DIAGNOSTICS_REPLAY=1 --host-env MMORPG_DIAGNOSTICS_AUTO=0 --runs dispersed:4@seconds=40 --warmup 5` (release, the same storage), marked 20 s after the host served and again 26 s later, just before the run stopped the host:

| Bundle | Trigger's committed tick | Slice ticks | Records | Size | `--replay` |
| --- | --- | --- | --- | --- | --- |
| `incident-001-manual` | 1249 | 1200–1582 | 637 | 76 kB | 383 checkpoints verified, `sameCanonicalState: true` |
| `incident-002-manual` (host stopped during it) | 2810 | 2400–2921 | 772 | 82 kB | 522 checkpoints verified, `sameCanonicalState: true` |

The host's log reads `finished the capture in progress before stopping` for the second bundle, whose slice was taken as the host began to stop. `--replay-export` of an earlier run's slice (4 players, 152 commands, no chat) wrote a 0600 copy that replays to the same state hash; its printable strings were only the four opaque character IDs. The windows counted the bots' fights (11 damage applications over the run; they strike without timed swings, so `playerSwings` stayed 0). Each replay re-ran 6–9 s of simulation in about 1.5 s (release, content loading included), without the commit and scheduler waits the windows show: those stay external conditions.
