# Playtest diagnostics and incident capture

A durable Greyhaven host can record a bounded, numeric history of its own work and write an incident bundle on a manual mark or a sustained anomaly, so a slow playtest leaves evidence a coding agent can read without anyone assembling logs (#1496). It is opt-in, off the tick and changes no gameplay: authority, determinism, replay, the wire and storage formats stay as they are.

## Turn it on

Set one variable on a durable host (`MMORPG_PERSISTENCE_MODE=bootstrap|recover`, or the trusted-LAN handoff host); other host modes refuse it:

```sh
MMORPG_DIAGNOSTICS_DIR=/var/lib/mmorpg/diagnostics   # created 0700; one incident-NNN-<trigger>/ per capture
MMORPG_DIAGNOSTICS_AUTO=0          # optional: manual marks only (default 1: also capture sustained anomalies)
MMORPG_DIAGNOSTICS_CPU_STACKS=0    # optional: never start perf after a trigger (default 1, where the kernel permits)
MMORPG_DIAGNOSTICS_SCENARIO=crowd:16@contention=1   # optional: the workload, a short token, for the reproduction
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
| the zones (`diagnostics::ZoneDiagnostics`) | ticks, players, creature AI evaluations and visits, physics moving bodies and mover pairs, interest query allocations, projections, interest candidates, peak local density (most units one projection found in its radius), entity records, encoded projection bytes |
| the process (runtime-profiler#164) | process and per-thread CPU ticks, RSS and its kernel high-water mark |

game-server's timings are the host's aggregate over its zones; the zone counters add the zones together. Elapsed time includes waiting; the CPU figure is the measuring thread's own time, so a timing with elapsed time far above its CPU was waiting (storage, a lock, scheduling), and one measured as elapsed only is an await.

The zone adds its counters with 7 relaxed atomic updates per tick and 5 per player projection (`zone-diagnostics-tick` in `.performance/contract.json`); everything else runs on the worker. Without `MMORPG_DIAGNOSTICS_DIR` the adapter holds no recorder and does nothing.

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
```

`summary.json` holds the trigger (manual or automatic, the broken rules, the label, monotonic and wall-clock time for correlating with scenario markers), the build (commit, protocol ID, content revision, profile), the configuration and thresholds, the last 128 sampled seconds, the worker's own cost per sample, the attribution, the reproduction and the collectors that are unavailable. The attribution compares the incident (the trigger's sustained windows and the post-trigger period) with ordinary earlier seconds (no rule broken, zones ticking, at least ten seconds before) and ranks the timings that grew, with their CPU share and the workload beside them (players, density, creature AI, mover pairs, projection bytes). Its verdict says `clean` when no rule broke, and `uncertain` when there is no ordinary baseline or nothing grew by 5 ms per second.

`profile/live-capture.json` keeps 120 pre-trigger and the post-trigger windows of 16 of the numbers above (`summary.json` names them in `profile.counters`) plus process and thread CPU. After a trigger runtime-profiler starts `perf` for the post-trigger period and symbolizes its hotspots (`summary.json`'s `profile.topHotspots`); where the kernel refuses (`kernel.perf_event_paranoid` above 2 without `CAP_PERFMON`) it records `permission-denied`. Stacks from before a trigger are never available.

To compare a fix, run the same scenario before and after and compare the two summaries' windows and attribution; `runtime-profiler validate --bundle profile` checks a bundle's integrity.

## Reproduction

The summary separates what replays from what does not:

- **Deterministic.** Each zone's epoch and committed tick at the trigger. Its durable journal holds the commands since its last checkpoint, so recovering a copy of the world (`greyhavenctl backup`, then restoring into an isolated instance) replays that simulation work exactly. The journal is the game's private replay material; it stays in the world's storage and never enters a bundle.
- **External conditions.** Disk, network and CPU contention are not replayed. The summary records what was observed (commit and backpressure times, scheduler lag, process CPU and RSS) and, for a load-capacity run, the scenario and its injected conditions (`contention=1`, `delay`, `loss`) as the command to repeat it.

## Privacy and retention

The worker writes only numbers, fixed names, zone ids, epochs, ticks, build identities and validated labels: no player, character or account identity, chat, commands, payloads, replay data, paths, credentials or logs. runtime-profiler keeps command lines, environment values, process names, raw perf data and paths out of its bundle. The directory is 0700 and bundles stay on the host's machine until someone copies them; nothing is uploaded. Delete the directory to discard them; a host never deletes or rotates bundles itself, the quotas bound how many one process writes.

## Unsupported

Heap and lock profiles (runtime-profiler reports them unsupported); allocation volume (RSS only); CPU stacks before a trigger; client frame time and input latency (this is the host's view; the browser's are `scripts/profile-browser.py`); wire bandwidth (projection bytes are counted before transport framing); per-zone game-server timings (the windows aggregate the host's zones).

A capture still in its post-trigger period when the host stops is not written.

## Playtest evidence (2026-12-04)

`scripts/load-capacity.py --memory-max 8G --diagnostics --runs crowd:16@seconds=100 --runs crowd:16@contention=1,seconds=100` on one AMD Ryzen 7 5700X (shared with other work; release build, PostgreSQL 17 primary + standby and RustFS from `deploy/greyhaven/compose.yaml`), each run marked with `--operator … mark` about 65 s after its host started:

| Run | Bundle | Trigger | Verdict | Anomalous windows | Top timings (baseline → incident, ms/s) |
| --- | --- | --- | --- | --- | --- |
| crowd 16 | `incident-001-manual` | mark `steady-state-normal` | clean | 0 of 10 | SnapshotEncoding 2.6 → 2.7 (CPU share 0.73) |
| crowd 16, `contention=1` | `incident-001-automatic` | `slow-commit` at 6 s | uncertain: no ordinary baseline | 6 of 9 | CommitElapsed 930, SchedulerLag 424, CommitBackpressure 191 (elapsed only) |
| crowd 16, `contention=1` | `incident-002-manual` | mark `steady-state-contention` | SchedulerLag grew most, elapsed only (waiting) | 9 of 10 | SchedulerLag 57 → 416, CommitElapsed 759 → 1057, CommitBackpressure 0 → 186 |

The contention bundles attribute the slow ticks to waiting on durable commits (backpressure and the scheduler lag it causes, no CPU), the normal one finds nothing; zone tick counts and game-server's agree (60 per second in steady state). An earlier run on the busier machine also captured a real startup incident without contention: while 16 bots claimed their characters, commits took 0.5–3.3 s and ticks stalled for seconds (`stalled`, `slow-commit`). Bundles were 0.09–0.37 MB. The worker's sample cost was 0.6–0.7 ms median and 1.1–1.8 ms max per one-second sample (about 0.07 % of one core); the host's RSS was within 10 MiB of a run without diagnostics, and run-to-run tick rates were dominated by the machine's storage noise (the run without diagnostics was the slow one), so end-to-end overhead is below what this machine can resolve. `perf` was refused (`kernel.perf_event_paranoid=4`), recorded as `permission-denied`; no CPU stacks were collected. A scan of the bundles found no bot character names, host names, addresses, paths or credentials.
