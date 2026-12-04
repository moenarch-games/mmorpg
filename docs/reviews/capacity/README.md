# Greyhaven host capacity: sustained multiplayer load (#1359)

**Verdict after #1449: a durable Greyhaven zone holds 60 Hz at 64 players when its storage
keeps up.** The storage worker no longer rebuilds the zone each tick, and the zone keeps ticking
while one commit is in flight. 64 crowd or dispersed players ran at **60.0 Hz** with
command→ack p95 **60–66 ms** with the databases on tmpfs, and 64 crowd players ran at **59.8 Hz**
on disk (ack p95 161 ms, commit p95 82 ms on a busy workstation). A slow disk now raises ack
latency up to the commit window (1 s) instead of slowing the world. Every committed profile
checked equalled what its player was last shown, including characters that earned progression.
A killed host recovered at exactly the tick its journal last committed. Claims and logouts
[no longer wait for durability one at a time per zone](#after-1449-concurrent-claims-and-logouts):
on a quiet disk 64 players join in 0.4 s (p50; 1.8 s before) at 60 Hz with ack p95 65–88 ms,
and every logout of every run completed. A host [holds about 0.9 GiB at 64 players](#after-1476-host-memory),
slow storage included (6–8 GiB before #1476), about 0.6 MiB of it per player. What still limits
a durable host is a wave of joins faster than admission (the 32-unclaimed-session limit).

The rest of this report, from [What ran](#what-ran) on, is the #1359 baseline before #1449: on
that build a durable zone served **3–7.6 ticks per second instead of 60** at every population
from 8 to 64 players, and it stayed bounded and authoritative while doing so.

Timings here are wall-clock evidence from one shared workstation, never gates (Atlas 7.1.i1256).
The deterministic contracts stay in `.performance/contract.json` and the scenario tests, and
`.performance/runtime.json` gains no budget from this report.

## Diagnose the remaining login bottleneck

The [raw post-#1476 runs](runs/w-memory-after.json) hit the 32-session limit both during a join
wave and under disk contention. At 64 joins/s, four connections were refused before their
claim, even though successful joins took 308 ms at p95 and the bots recorded zero claim retries.
At 4 joins/s with disk contention, 16 connections hit the same limit. Successful joins took
25.1 s at p95 and the bots recorded 153 control retries. The ordinary 4 joins/s run reached
64/64 with 71 retries and 15.0 s at p95. These percentiles cover successful joins through the
first projection. The control retries cover the capability probe as well as the claim.

A slot frees when the simulation accepts the replayable admission input. The durable host
acquires and confirms the fenced lease before that input, loads reward receipts, and submits
the inputs under the runtime lock. Successful admission still takes a canonical zone snapshot
for rollback under that lock. The later wait for the admission tick to commit delays the
client's reply, after the slot has been freed. Older captures measured tick commits during
sustained play, so they cannot time these stages during login.

On an isolated Linux Docker host with Rust, repeat the same release and workload across disk
and tmpfs. The disk sweep also repeats both arrival rates under direct-I/O contention.

```sh
python3 scripts/load-capacity.py --memory-max 8G --max-players 64 --out ../login-disk \
    --seconds 30 --warmup 75 --runs crowd:64@join-rate=4 --runs crowd:64@join-rate=64 \
    --runs crowd:64@join-rate=4,contention=1 --runs crowd:64@join-rate=64,contention=1
python3 scripts/load-capacity.py --memory-max 8G --max-players 64 --out ../login-tmpfs \
    --storage tmpfs --seconds 30 --warmup 75 \
    --runs crowd:64@join-rate=4 --runs crowd:64@join-rate=64
```

In each `summary.json`, compare `load.joined`, `load.joinMs`, `load.claimRetries` and the terminal
join errors, alongside `joinWindow.samples`. The latter preserves the operator's tick, commit
lag, last completed tick-commit duration, and connected and occupied transport slots from
load-generator launch through warmup, with sampled host RSS. The session counts include
unclaimed sessions and cannot show their occupancy directly. Missing status is recorded as
`null`, and the samples cannot resolve sub-sample spikes or time individual lease transactions.

If the refusals track storage, time the lease transaction and receipt loading before changing
the admission flow. If they persist on tmpfs with low commit lag, measure time waiting for the
runtime lock and time spent capturing the admission snapshot. For a candidate fix, repeat the
matched runs and compare refusals, p95 join time, tick cadence and peak sampled RSS. Check the
committed profiles with the harness's existing progression comparisons.

## After #1476: host memory

A durable host's resident memory climbed to 6–8 GiB at 64 players whenever joins or commits
were slow, and stayed there. A jemalloc heap profile of the host (`--host-env` with
`LD_PRELOAD=libjemalloc.so.2` and `MALLOC_CONF=prof:true,prof_accum:true,…`, read with `jeprof`)
showed only 270–390 MB live at any sampled moment, with 37 GB allocated in a three-minute
contention run. 80 % of that came from building a whole zone, physics world included (its
static triangle meshes and the debris response lanes' copies of them), twice for every join:

- **A new character's first record** (`CharacterRecord::fresh`) built a scratch zone to place
  one character: about 240 MB for a moment, in the claim handler. Since #1449's per-player turns
  these run side by side, and a grouped claim commit released dozens of them at once; each
  thread's allocator arena kept what it had used. The host now captures a template for every
  class choice from one scratch zone per zone, the first time a character is created there, and
  copies it with the new ID (`fresh_characters.rs`; a test checks all 14 class choices in two
  zones against `CharacterRecord::fresh`).
- **Admission** staged every stored character on a zone restored from the live zone's canonical
  snapshot, another ~240 MB under the runtime lock, so joins also slowed the tick. It now admits
  on the live zone; a record core refuses still leaves the zone exactly as it was, by restoring
  the snapshot taken first (only on refusal), and replay is unchanged because restore is exact
  and a journal is replayed only by the release that wrote it (ADR 0015).

Runs from 2026-12-02 evening (60 s, 8 GiB cap, disk volumes, the system allocator), one harness
invocation per run, the #1475 build (`a0fb24fe`) and this branch alternating. The disk was busy
throughout (commit p95 0.5–1.1 s on most runs). *Host RSS max* is the harness's sampled maximum,
*peak* the kernel's high-water mark (`VmHWM`).

| Run | Build | Joined | Committed tick Hz | Ack p50 / p95 ms | Commit p50 / p95 ms | Errors | Host RSS max MiB | Peak MiB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| crowd 64 | before | 64/64 | 45.0 | 265 / 895 | 547 / 923 | 0 | 6266 | 6266 |
| crowd 64 | after | 64/64 | 53.6 | 313 / 618 | 271 / 484 | 3 ¹ | **926** | **927** |
| crowd 64, wave (64 joins/s) | before | — | — | — | — | out of memory ² | — | ≥ 6590 |
| crowd 64, wave (64 joins/s) | after | 60/64 | **60.0** | 37 / **57** | 13 / 19 | 4 ¹ | **923** | **923** |
| crowd 64, contention=1 | before | 56/64 | 53.3 | 290 / 690 | 318 / 725 | 29 ¹ | 8075 | 8076 |
| crowd 64, contention=1 | after | 48/64 | 41.0 | 173 / 1089 | 518 / 1088 | 16 ¹ | **912** | **912** |
| crowd 1 | after | 1/1 | 56.4 | 181 / 533 | 205 / 604 | 0 | 887 | 887 |
| crowd 16 | after | 16/16 | 60.0 | 20 / 23 | 5 / 6 | 0 | 896 | 897 |
| crowd 16, host killed and recovered mid-window | after | 16/16 | 58.2 ³ | 194 / 605 | 144 / 352 | 16 ⁴ | 901 | — |

Rows come from `runs/v-memory-before.json` and `runs/w-memory-after.json`. ¹ Joins refused at
the 32-unclaimed-session limit or claims that waited out the 5 s control deadline while commits
took up to 1.1 s. ² The kernel ended the run at the 8 GiB cap 50 s in (the host at 6.4 GiB 3 s
before); it left no summary. ³ Includes the outage. ⁴ The bots' projection timeout during the
outage; all 16 resumed and logged out.

- **Bounded.** Every run after the fix peaked at 0.89–0.93 GiB, whatever the disk did, against
  6.3–8 GiB before. The host's memory is now a fixed ~0.89 GiB (the zone, its physics world, the
  one scratch zone for the first character and what the allocator keeps of them) plus about
  **0.6 MiB per player** ((926 − 887) / 63). Much of the fixed part is what glibc keeps after
  startup: with jemalloc preloaded, a 64-player run on a quiet disk settled at 0.33–0.47 GiB
  (live heap 273 MB). A 4 GB server has room for one zone at 64 players with its databases.
- **Faster joins.** Admission no longer restores a zone under the runtime lock: the 64-joins/s
  wave held 60.0 Hz with ack p95 57 ms. Under contention, claims still wait for the commits they
  need, so slow storage still refuses some joins at the unclaimed-session limit.
- **Contracts.** Nothing changed in commits, leases or acknowledgement. The killed host
  recovered at **2219**, exactly its journal's last committed tick, and every profile checked
  (205 after the fix, 92 with earned progression) equalled what its bot was last shown, none
  lost or duplicated.

## After #1449: concurrent claims and logouts

The character control held one turn per zone for each claim or logout until its admission or
release was durable, so joins and logouts queued behind each other's commits. Now a turn is
per player, claims queued at the zone's storage worker acquire their leases in one fenced
transaction with one standby confirmation, a claim captures only its own player's record, the
standby confirmation polls from 1 ms instead of every 10 ms, and a recovered writer counts its
checkpoint interval from the last published checkpoint
([ADR 0022](../../adr/0022-batched-durable-commits.md)). Runs from 2026-12-02 evening (60 s,
8 GiB cap, disk volumes). Main (`046bbee5`) and this branch ran alternately in the same hour
where marked ‡; the disk swung from 0.3 ms to 170 ms per `fdatasync` within it.

| Run | Build | Joined | Logged out | Join p50 / p95 s | Committed tick Hz | Ack p50 / p95 ms | Commit p50 / p95 ms | fdatasync ms | Errors | Host RSS max MiB | Profiles checked / with progress / lost / duplicated |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| crowd 64 ‡ | main | 64/64 | 64 | 1.8 / 4.0 | 60.0 | 49 / 81 | 20 / 36 | 0.3 | 0 | 2809 | 64 / 59 / 0 / 0 |
| crowd 64 ‡ | branch | 64/64 | 64 | **0.4 / 0.6** | 60.0 | 39–52 / **63–87** | 18–25 / 27–36 | 0.3 | 0 | 1674–1909 | 64 / 58 / 0 / 0 (×2) |
| crowd 64 | branch (final) | 64/64 | 64 | **0.4 / 0.6** | **60.0** | 51 / **88** | 25 / 36 | 0.3 | 0 | 1682 | 64 / 58 / 0 / 0 |
| dispersed 64 | branch (final) | 64/64 | 64 | **0.4 / 0.6** | **60.0** | 49 / **65** | 21 / 25 | 0.3 | 0 | 1855 | 64 / 12 / 0 / 0 |
| crowd 64, busy disk | main | 33/64 | 29 | 58.2 / 61.8 | 42.6 | 261 / 748 | 344 / 754 | 0.3 † | 35 ¹ | 6856 | 29 / 22 / 0 / 0 |
| crowd 64, busy disk ‡ | main | 56/64 | **11** | 40.6 / 46.6 | 52.4 | 269 / 600 | 248 / 559 | 0.3 † | 53 ² | 6749 | 11 / 9 / 0 / 0 |
| crowd 64, busy disk | branch | **64/64** | **64** | 2.5 / 8.7 | 48.8 | 360 / 981 | 429 / 885 | 170.1 | **0** | 4168 | 64 / 36 / 0 / 0 |
| crowd 64, contention=1 | main | 53/64 | 53 | 21.3 / 27.3 | 47.0 | 391 / 921 | 465 / 737 | 53.1 | 28 ¹ | 7324 | 53 / 43 / 0 / 0 |
| crowd 64, contention=1 ‡ | main | 41/64 | 37 | 40.3 / 45.1 | 50.4 | 330 / 683 | 272 / 540 | 3.7 | 27 ¹ ² | 6698 | 37 / 29 / 0 / 0 |
| crowd 64, contention=1 ‡ | branch | 50/64 | 50 | 14.9 / 20.2 | 49.3 | 272 / 724 | 339 / 569 | 41.8 | 14 ¹ | 7703 | 50 / 23 / 0 / 0 |
| crowd 64, contention=1 | branch | **64/64** | 64 | 16.4 / 22.9 | 52.2 | 223 / 544 | 229 / 939 | 131.1 | 30 ³ | 6183 | 64 / 22 / 0 / 0 |
| crowd 64, contention=1 | branch (final) | 56/64 | 56 | 23.6 / 27.3 | 49.1 | 246 / 815 | 342 / 711 | 3.9 | 8 ¹ | 8059 | 56 / 29 / 0 / 0 |
| crowd 64, wave (64 joins/s, 64 logouts at once) | main | 32/64 | 32 | 17.3 / 17.6 | 60.1 | 42 / 97 | 16 / 59 | 114.0 | 32 ¹ | 5629 | 32 / 32 / 0 / 0 |
| crowd 64, wave ‡ | main | 35/64 | 35 | 11.6 / 11.8 | 60.0 | 30 / 51 | 13 / 20 | 1.2 | 29 ¹ | 5781 | 35 / 35 / 0 / 0 |
| crowd 64, wave | branch (final) | 49/64 | 49 | 6.3 / 6.6 | 60.0 | 37 / 56 | 10 / 20 | 0.3 | 15 ¹ | 6853 | 49 / 31 / 0 / 0 |
| crowd 16, host killed and recovered mid-window | branch (final) | 16/16 | 16 | 0.4 / 0.5 | 56.9 ⁴ | 20 / 26 | 4 / 5 | 0.5 | 16 ⁵ | 1546 | 16 / 1 / 0 / 0 |

Rows come from `runs/s-claims-main.json` (main) and `runs/t-claims-after.json` (this branch).
† The probe ran before the other builds' I/O started; commits show the disk was busy.
¹ Joins refused with "too many sessions are waiting to claim a character" (32 unclaimed sessions
per zone). ² Logouts that waited out the 5 s control-stream deadline: 45 of 56 in that run.
³ Bots' 5 s projection timeout while commits took up to 0.9 s. ⁴ Includes the outage. ⁵ The
bots' projection timeout during the outage; all 16 resumed and logged out.

- **Joins and logouts.** On a quiet disk every bot joined in 0.4 s at p50 (main: 1.8 s) and
  every logout of every branch run completed, including a wave of 49 at 64 per second (a
  diagnostic run of the same wave timed logouts at 58 ms each); main lost 45 of 56 logouts to
  the control deadline on a busy disk. Under contention, claims still
  take as long as the commits they wait for, so joins at 4/s hit the unclaimed-session limit
  less often than on main (8–14 refused against 27–28, or none) but not never.
- **Targets.** 60 Hz with 64 crowd or dispersed players on disk, ack p95 63–88 ms whenever the
  disk is quiet (target 100 ms); the 161 ms of the stage-2 report was a busy disk, as main's
  81 ms in the same hour shows. Under contention ack p95 stays within window + commit time.
- **Recovery.** Killed 30 s into the window: recovered at **2855**, exactly the journal's last
  committed tick, ready 2.8 s after the kill. Before the checkpoint-interval fix the recovered
  writer restarted its 10 s checkpoint clock at the recovered tick; with commits landing every
  tick its journal reached the 900-batch limit 7 s later and the host stopped (fail-closed,
  `final-recovery` in the raw output, not in `runs/`).
- **Integrity.** Every committed profile checked in these runs equalled what its bot was last
  shown: none lost or duplicated, including the grouped claims and the recovered host.
- **Next commit sooner (game-server PR #108).** Starting the next batch the moment a commit
  lands, instead of at the next tick, saves up to one tick per acknowledgement. Patched in
  locally it measured ack p95 67 and 71 ms against 63 and 87 ms without it, inside the noise
  (`runs/u-claims-next-batch.json`); mmorpg follows game-server `main` once it merges.
- **Still limiting: a join wave and memory.** At 64 joins per second, admission takes 1.5–2.5 s
  while 64 claims queue for the zone's runtime lock, so sessions past the 32-unclaimed limit are
  refused (49/64 joined, main 32–35). Host RSS grows whenever joins or commits are slow and is
  not released: 1.7–1.9 GiB at 64 players on a quiet disk, 6–8 GiB after a slow join phase on
  main and branch alike. With the branch admitting all 64 during slow commits, three runs (a
  64-player wave and two contention runs) crossed the 8 GiB cap and the out-of-memory killer
  ended them. It is not allocator fragmentation: with jemalloc preloaded the wave still held
  5.4 GiB. Profiled in #1476: [two whole-zone builds per join](#after-1476-host-memory), since
  removed.

## After #1449: pipelined durable commits

Three changes: the storage worker reads each commit's records from the decoded snapshot instead
of restoring the zone (#1462); game-server keeps a zone ticking while one commit is in flight and
publishes only committed ticks (game-server ADR 0016), with checkpoint snapshots limited apart
from client frames (ADR 0017); and this host commits multi-tick batches
([ADR 0022](../../adr/0022-batched-durable-commits.md)), with the window adjustable through
`MMORPG_MAX_UNCOMMITTED_MS` (default 1000; `window=0` below commits serially on the same build,
as before). Runs from 2026-12-02 (60 s each, 8 GiB cap), on the same shared workstation, whose
other builds kept the disk busy most of the afternoon; `contention=1` adds a direct-I/O `dd`
writer on the database volumes' filesystem.

| Run | Storage | Joined | Committed tick Hz | Projections /player/s | Ack p50 / p95 ms | Commit p50 / p95 ms | Lag ticks p50 / max | fdatasync ms | Errors | Profiles checked / with progress / lost / duplicated |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| crowd 64 | tmpfs | 64/64 | **60.0** | 34.1 | 40 / **60** | 17 / 23 | 2 / 4 | 0.0 | 0 | 64 / 59 / 0 / 0 |
| dispersed 64 | tmpfs | 64/64 | **60.0** | 29.4 | 47 / **66** | 18 / 26 | 2 / 4 | 0.0 | 0 | 64 / 18 / 0 / 0 |
| crowd 64, window=0 (serial) | tmpfs | 64/64 | 30.7 | 30.7 | 58 / 81 | 29 / 35 | 1 / 1 | 0.0 | 0 | 64 / 59 / 0 / 0 |
| crowd 32 | disk | 32/32 | **60.0** | 38.6 | 40 / 62 | 17 / 25 | 2 / 6 | 105.6 | 0 | 32 / 30 / 0 / 0 |
| crowd 64 | disk | 64/64 | **59.8** | 17.0 | 96 / 161 | 45 / 82 | 5 / 11 | 0.3 | 0 | 64 / 46 / 0 / 0 |
| crowd 64, window=0 (serial) | disk | 64/64 | 17.8 | 19.7 | 97 / 170 | 39 / 101 | 1 / 1 | 1.2 | 0 | 64 / 57 / 0 / 0 |
| crowd 16 | disk, busy | 16/16 | 54.5 | 4.9 | 204 / 641 | 197 / 625 | 20 / 60 | 160.6 | 0 | 16 / 11 / 0 / 0 |
| crowd 64 | disk, busy | 64/64 | 56.9 | 12.2 | 70 / 470 | 132 / 409 | 11 / 57 | 0.3 | 37 ¹ | 27 / 23 / 0 / 0 |
| crowd 32, contention=1 | disk | 32/32 | 47.4 | 4.8 | 196 / 394 | 265 / 555 | 22 / 60 | 59.6 | 10 ¹ | 22 / 19 / 0 / 0 |
| crowd 32, contention=1, window=0 (serial) | disk | 3/32 | 3.9 | 2.6 | 373 / 1111 | 396 / 1083 | 1 / 1 | 127.2 | 29 ² | 3 / 0 / 0 / 0 |
| crowd 32, contention=1, window=2000 | disk, busy | 12/32 | 51.2 | 1.7 | 444 / 1038 | 368 / 1450 | 50 / 120 | 0.7 | 29 ² | 3 / 3 / 0 / 0 |
| crowd 64, contention=1 | disk | 7/64 | 24.0 | 0.8 | 889 / 2802 | 703 / 1400 | 60 / 60 | 99.2 | 71 ² | 0 / 0 / 0 / 0 |
| crowd 16, host killed and recovered mid-window | disk, busy | 16/16 | 41.4 ³ | 2.1 | 297 / 879 | 341 / 879 | 31 / 60 | 212.0 | 16 | 16 / 14 / 0 / 0 |

Rows come from `runs/n-pipelined-tmpfs`, `o-pipelined-disk`, `p-pipelined-disk-recovery`,
`q-pipelined-contention` and `r-pipelined-disk-busy` (its dispersed and crowd 64 rows ran under
the same heavy outside I/O, 91–98 ms fdatasync, and joined 7 and 34 of 64 ²). *Committed tick Hz* is
the host's own committed-tick rate (operator status); the bots' tick column of `--summarize`
overcounts now that projections arrive in batch bursts. *Lag* is the simulation's lead over the
last durable commit, bounded by the window (60 ticks at 1 s). ¹ Logouts that waited out the 5 s
control-stream deadline (below). ² Claims that did (below). ³ Includes the outage.

- **Targets.** 60 Hz at 64 players holds whenever storage keeps up: 60.0 Hz crowd and dispersed on
  tmpfs, 59.8 Hz crowd on disk. Ack p95 stays under 100 ms when a commit is fast (60–66 ms on
  tmpfs, 62 ms at 32 players on disk); with 64 players a disk commit takes 45 / 82 ms, and an ack
  waits for the commit in flight and then its own, so p95 was 161 ms. Serial commits on the same
  build reach 30.7 Hz (tmpfs) and 17.8 Hz (disk) at 64.
- **Contention.** While a commit takes less than the window, the world keeps ticking and the lag
  absorbs it: 47–57 Hz with commit p95 409–625 ms and ack p95 394–641 ms, inside window + commit.
  Serial commits under the same writer fell to 3.9 Hz. Commits longer than the window (p95
  1.4 s) make the world wait for storage, as designed (24 Hz); a 2 s window kept 51 Hz.
- **Recovery.** The host was killed 30 s into the window with 16 players. The journal's last
  committed tick was 2157; the restarted host recovered at **2157** (its status, sampled just
  before the kill, still showed 2125), ready 6.8 s after the kill, 8.8 s outage. Multi-tick
  journal rows recover like single-tick ones (`hosted_worker_commits_a_multi_tick_batch_with_an_ended_session`).
- **Integrity.** 500 committed profiles checked, 352 of them with earned progression (experience,
  copper, levels from kills), none lost or duplicated. A grant receipt committed twice stops the
  host (the ledger refuses it); none did, across batches of up to 60 ticks.
- **Next limit: serialized claims and logouts.** The character control service handles one claim
  or logout per zone at a time and holds that turn until the character's admission or release is
  durable, about two commits. On a fast disk that is 40 ms; under contention it is 0.5–3 s, so
  joins queue past the 5 s control-stream deadline and the session limit for unclaimed players,
  and 64 simultaneous logouts time out at the client (the harness then cannot check those
  profiles). Waiting for durability outside the zone's turn would remove this limit. It did:
  [above](#after-1449-concurrent-claims-and-logouts).
- **Memory.** The host's RSS reached 6.9–7.1 GiB at 64 players on disk, in both commit modes,
  against 2.7–3.1 GiB with the same load on tmpfs: close to the 8 GiB cap ([fixed by
  #1476](#after-1476-host-memory)).

## What ran

- **Harness:** `scripts/load-capacity.py` (opt-in; no CI job runs it) starts release
  `mmorpg-zone-host` processes and the deployment's storage services from
  `deploy/greyhaven/compose.yaml` in Docker. It drives them with `mmorpg-scenario load`: one real
  WebTransport session per bot through a loopback relay that counts UDP bytes and can add delay and
  loss. Each bot claims a durable character over the character control and sends the native
  client's command frames. While a run lasts, the harness samples each host's operator status
  (committed tick, commit time, journal, checkpoints), per-thread CPU and RSS from `/proc`, the
  database containers, PostgreSQL commits, WAL and standby replay lag. Afterwards it reads every
  logged-out character's committed profile and compares it with the level, experience and copper
  the bot was last shown. See [docs/SCENARIOS.md](../../SCENARIOS.md#load-against-real-hosts-1359).
- **Mixes:** `crowd` bots walk the `vale-wolf-hunt` route from the hub and fight what they
  meet along it, all at the same few places: dense interest, combat and creature AI. `dispersed`
  bots roam between random creature sites. `seam` bots walk back and forth through the Seam Test
  seam between two hosts, following each redirect (cross-zone travel through the routing of
  #1429, #1139). Options cover two zones on one host, 50 ms one-way delay with 2 % loss each way,
  2 reconnects per bot-minute, and a host killed with SIGKILL and recovered mid-window.
- **Hosts:** *durable* is the production path (`MMORPG_PERSISTENCE_MODE`, PostgreSQL 17 primary
  plus a streaming standby confirmed on every commit, checkpoints in RustFS, an S3 server). *memory*
  is the development host (file characters, no database). It is a baseline that shows what
  simulation, projection and transport sustain without the durable commit.
- **Machine:** AMD Ryzen 7 5700X (8 cores / 16 threads), 30 GiB RAM, Ubuntu 26.04.1 LTS,
  kernel 7.0.0-44, NVMe SSD (the RTX 3060 Ti GPU plays no part). This is a shared workstation: other
  agents' builds ran throughout, with a 1-minute load average of 4–11. A single 8 kB
  `fdatasync` on the database volume (`pg_test_fsync`, probed per run) cost anywhere from
  0.3 ms to 133 ms depending on their I/O.
- **Topology:** everything on loopback. Hosts, bots and the database containers share the
  machine, and the harness checks every container's memory.
- **Build/content:** main `2a1a61b2` plus this branch's harness (host code unchanged); release
  profile, `mmorpg-game-server/postgres`; rustc 1.100.1; protocol `0011bed9`; Greyhaven content
  revision `ac479c3f9255f0e5`.
- **Memory safety:** every run ran under `--memory-max 8G`, its own `systemd-run --user --scope`
  with `MemoryMax=8G` and `MemorySwapMax=0`. That covers the hosts, the bots and the harness; the
  Docker databases stay outside the scope at 40–125 MiB each. The harness also aborts a run when
  the machine's available memory falls below 4 GiB, and it refuses to start without a cap or
  `--max-players`. An earlier, uncapped attempt at 512 players took the machine into the
  out-of-memory killer.
- **Durations:** the window is 60–90 s per run, 600 s for the soaks, after all bots joined
  (4 joins/s, 0.5/s in the crowd soak) and 30–40 s of warmup. Bots send 10 commands/s.
- **Raw data:** [`runs/`](runs/) holds each sweep's `summary.json` (schema
  `mmorpg.capacity-run/v1`, with per-second timelines). `scripts/load-capacity.py --summarize
  runs/*.json` prints the table below.

## Results

| Run | Host | Joined | Served tick Hz | Projections /player/s | Command→ack p50 / p95 / p99 ms | Host CPU cores | Host RSS max MiB | Down kbit/s /player | Commit ms p50 / p95 | fdatasync ms | Errors | Load avg |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| crowd 16 (90 s) | memory | 16/16 | 60.0 | 60.0 | 13 / 22 / 23 | 0.22 | 895 | 437 | – | – | 16 | 4.1 |
| crowd 64 (90 s) | memory | 16/64 | 60.8 | 60.1 | 14 / 21 / 23 | 0.23 | 4236 | 498 | – | – | 57 | 5.2 |
| dispersed 64 (90 s) | memory | 64/64 | 60.0 | 60.0 | 16 / 26 / 28 | 0.61 | 2146 | 498 | – | – | 0 | 5.1 |
| crowd 16 (90 s) | durable (disk) | 12/16 | 3.9 | 1.9 | 11983 / 23105 / 24770 | 0.40 | 2733 | 19 | 184 / 488 | – | 4 | 4.4 |
| dispersed 16 (90 s) | durable (disk) | 16/16 | 5.4 | 2.3 | 18157 / 24745 / 25510 | 0.73 | 2579 | 23 | 11 / 445 | – | 0 | 5.2 |
| crowd 64 (90 s) | durable (disk) | 11/64 | 7.6 | 3.5 | 14229 / 24415 / 25343 | 0.98 | 6538 | 66 | 6 / 8 | – | 53 | 5.8 |
| crowd 8 (delay=50, loss=0.02, churn=2.0, 60 s) | durable (disk) | 8/8 | 7.3 | 2.5 | 10117 / 23361 / 25246 | 0.97 | 1507 | 25 | 7 / 14 | – | 3 | 6.9 |
| crowd 16 (zones=2, 60 s) | durable (disk) | 16/16 | 6.0 | 2.6 | 21894 / 25301 / 25569 | 1.92 | 2450 | 23 | 8 / 17 / 8 / 17 | – | 0 | 5.2 |
| seam 8 (60 s) | durable (disk) | 8/8 | 59.3 | 50.9 | 15 / 51 / 113 | 0.38 | 31 | 210 | 8 / 15 / 7 / 14 | – | 0 | 9.0 |
| crowd 8 (host killed and recovered mid-window, 60 s) ¹ | durable (disk) | 8/8 | 7.5 | 1.6 | 21169 / 25224 / 25506 | – | 1652 | 14 | 7 / 9 | – | 9 | 11.1 |
| seam 16 (60 s) | durable (disk) | 16/16 | 3.6 | 1.4 | 9636 / 22736 / 24650 | 0.06 | 30 | 9 | 441 / 1195 / 456 / 1059 | 79.8 | 25 | 8.2 |
| crowd 8 (host killed and recovered mid-window, 60 s) ¹ | durable (disk) | 8/8 | 6.8 | 1.4 | 21605 / 25184 / 25382 | – | 1652 | 13 | 7 / 9 | 27.8 | 16 | 11.5 |
| seam 8 (20 s) | durable (disk) | 8/8 | 1.3 | 0.4 | 9047 / 19719 / 20111 | 0.05 | 26 | 5 | 628 / 1343 / 633 / 953 | – | 11 | 7.0 |
| crowd 8 (host killed and recovered mid-window, 60 s) ¹ | durable (disk) | 8/8 | 2.5 | 0.6 | 18653 / 24256 / 25251 | – | 1805 | 7 | 237 / 423 | – | 16 | 10.2 |
| crowd 8 (host killed and recovered mid-window, 60 s) | durable (disk) | 8/8 | 7.6 | 3.0 | 11512 / 24420 / 25355 | – | 1654 | 27 | 7 / 9 | 0.5 | 8 | 8.0 |
| dispersed 16 (600 s soak) | durable (disk) | 5/16 | 5.5 | 1.2 | 14755 / 24736 / 25426 | 0.74 | 3030 | 13 | 5 / 334 | 0.3 | 19 | 3.6 |
| crowd 8 (600 s soak, 0.5 joins/s) | durable (disk) | 8/8 | 6.3 | 2.2 | 17700 / 24888 / 25111 | 0.85 | 1349 | 18 | 5 / 268 | 45.3 | 5 | 4.0 |
| crowd 8 (2 commands/s, 600 s soak, 0.5 joins/s) | durable (disk) | 8/8 | 5.3 | 2.9 | 911 / 12458 / 22990 | 0.90 | 1360 | 20 | 7 / 181 | 72.6 | 5 | 11.7 |

Rows come, in order, from `runs/m-memory`, `d-durable`, `e-durable-conditions`,
`f-durable-travel-recovery`, `h-durable-seam-recovery`, `g-durable-recovery`,
`i-durable-recovery` (its 5 s warm-up run is left out), `j-durable-soak`,
`k-durable-soak-crowd` and `l-durable-soak-hz2`. ¹ These ran before the bots learned to notice a
silent host and before the relay kept flows to a restarting host. Their bots never resumed
after the crash, so only the host-side recovery figures count. The memory and first durable
sweeps ran before the per-run `fdatasync` probe existed.

*Served tick Hz* is how far the zone tick advanced per second, as the bots saw it. *Projections*
counts the projections each bot received per second. *Commit* is the host's own per-tick
replicated-commit time (operator status). *fdatasync* is the sync latency the database volume had
when the run started. Rows marked *recovery* include the crash, so their host CPU is left out.

## The bottleneck: the durable publication gate does ~130 ms of serial work per tick

game-server's publication gate commits every tick before it is published. The tick task holds
the zone's runtime lock until the commit returns. The commit runs on the zone's storage worker
(`crates/mmorpg-game-server/src/persistence/hosted.rs`), and two parts of it make up nearly all of
a tick's wall time:

1. **Re-decoding the whole zone, every tick (CPU).** The worker's `State::tick` calls
   `ZoneGameServerAdapter::decode_stored_zone` on the tick's canonical snapshot, which rebuilds
   the zone with its content, only to read the character records out of it. On the saturated runs
   the storage-worker thread (`mmorpg-zone-persistence`) uses 0.93–0.98 cores while the
   tokio threads running the simulation use 0.02–0.05: about 125–155 ms of CPU per tick, whether 8
   or 64 players are connected. It is a cost per zone, not per player. Two zones on one host
   saturate two such threads (1.87 cores) and both run at 6 Hz. The Seam Test's small zones,
   on the same durable path, decode in about 2 ms (0.12 cores at 59 Hz).
2. **One synchronous replicated commit per tick (I/O).** Each tick's journal row commits with
   `synchronous_commit=on` on the primary. The worker then polls the standby every 10 ms until it
   has received and replayed that LSN (`persistence/replication.rs`). On most runs this took
   5–8 ms at p50 (p95 up to 488 ms). Whenever other work saturated the disk (per-run probes
   measured 28–133 ms per `fdatasync`), it took 240–630 ms at p50. The same durable path that
   served the small seam zones at 59 Hz then served them at only 1.3–3.6 Hz, with their hosts
   nearly idle (0.05 cores). An early 20-second smoke with the databases on tmpfs
   (`--storage tmpfs`, 15 ms commits) still ran Greyhaven at 4.5 Hz, which confirms that the
   decode, not the disk, sets Greyhaven's ceiling.

A 60 Hz tick has 16.7 ms. Greyhaven's decode alone takes eight times that, so the zone ticks at
1/(decode + commit), about 7 Hz at best. The host then degrades this way:

- **Commands back up, but stay bounded.** A datagram command needs the same runtime lock, so each
  session applies about one command per tick cycle while it sends ten. The backlog waits in the
  connection's QUIC datagram buffer, and command→ack latency rises through every run to a ceiling
  of about 25 s (p99 23–25.6 s in every Greyhaven durable run, the 600 s soaks included). Host
  RSS stays flat, so this queue is bounded in bytes and in latency, but no player could act with
  it. Cutting the bots to 2 commands/s, below the tick rate, brought command→ack p50 down from
  about 17 s to 0.9 s on the same host.
- **Admission is the first thing players would notice.** Claims serialize per zone and each one
  waits for its admission tick to commit. At 4 joins/s only 11 of 64 crowd bots, and in one soak
  5 of 16 dispersed bots, got in within the 60 s claim deadline (join p50 5–64 s). The rest were
  refused cleanly: either "too many sessions are waiting to claim a character" or a control
  exchange that ran past its deadline. Logouts wait for a commit the same way, which is why the
  bots now leave at the join rate instead of all at once.
- **Projections** reach each player at 1–3.5 Hz, so a 5 s gap is possible. The native client's
  5 s projection timeout then trips, as the bots' own did in the soak (3 of 5 sessions lost after
  resume retries).

## Integrity under overload

No authority, fencing or durability problem appeared in any run:

- **Progression:** 104 committed profiles of logged-out characters, from the durable runs, were
  compared with what each bot was last shown. None was lost, duplicated or missing, and no profile
  read failed. **None of those characters had earned anything** (all were level 1 with 0 XP). At
  3–7 Hz, with commands applied up to 25 s late, no durable bot completed a kill or reached a
  discovery even in the 10-minute soaks, so integrity with real grants is not demonstrated
  under load. On the development host the same bots did earn grants: up to level 2 with 132 XP
  in 90 s.
- **Crash and recovery** (8 players, host SIGKILLed mid-window; four runs): retiring the dead
  writer's grants took 29–91 ms. Recovery to ready took 4.6–5.8 s, an outage of 4.9–6.3 s. The
  recovered tick equalled the last committed tick every time (461, 409, 171, 452). In the last
  run, after the bots' resume fixes, all 8 sessions resumed on the recovered host (epoch 2) and
  logged out with matching profiles.
- **Journal and checkpoints:** the zone never lagged its committed tick (0 lag ticks). Retained
  journal batches peaked at 599 of 900, replay ticks at 599 of 1800, and headroom never fell below
  34 %. Checkpoints published to S3 throughout (6 in the 10-minute soak) with no failures, and the
  oldest checkpoint was 215 s old. No zone was ever fenced or degraded.
- **Database:** 4–14 commits/s and 9–48 KiB/s of WAL for Greyhaven zones. The two 59 Hz seam
  zones made 348 commits/s and 859 KiB/s of WAL, with the primary peaking at 62 % of a core;
  for Greyhaven the primary stayed under 15 %. Standby replay lag had a p95 of 0.5–495 ms and grew
  with disk contention. No container passed 125 MiB.

## Other measurements

- **Cross-zone travel** (8 bots crossing the seam continuously on a quiet disk, durable on both
  sides): 542 handoffs in 60 s with no errors. Redirect→arrival took 40 / 114 / 205 ms (p50 / p95 /
  p99), both hosts held 59 Hz, and command→ack was 15 / 51 / 113 ms.
- **Network conditions** (8 durable bots, 50 ms one-way delay with 2 % loss each way, 2 reconnects
  per bot-minute): 9 of 12 reconnects resumed, in 1.2 s at p50 and 2.2 s at worst. The other 3
  were refused: "player slot already has an active connection". The host had not yet seen the old
  connection close when the resume arrived 250 ms later.
- **Development host baseline** (no database): 64 dispersed players ran at a steady 60 Hz on 0.61
  cores, with command→ack at 16 / 26 / 28 ms. Each player received about 0.5 Mbit/s of
  projections at 60 Hz and sent 13 kbit/s. RSS was 0.9 GiB at 16 players and 2.1 GiB at 64, about
  26 MiB per additional player. Crowd combat at 64 broke admission there for a different reason:
  the development store fsyncs every changed character twice each second, claims and logouts
  queue behind it, and only 16 of 64 crowd bots got in (RSS climbed 2.5 → 4.2 GiB while claims
  failed). This is the LAN/dev path, not production.
- **An earlier, uncapped attempt** with the previous harness revision (whose crowd bots did not
  reach combat) put 256 players on the development host: 242 joined, 42 Hz served,
  command→ack p95 151 ms, 1.35 cores, 6.5 GiB RSS. The 512-player run that followed exhausted the
  machine's memory. These numbers are indicative only and are not in `runs/`.

## Recommendation

- **Before #1449: no safe capacity at the 60 Hz contract.** A durable Greyhaven world served 3–7
  Hz for any population. It stayed correct under that overload; it was not playable.
- **After #1449: 64 players at 60 Hz** on one zone while storage commits in tens of milliseconds
  ([above](#after-1449-pipelined-durable-commits)). Both fixes this section used to recommend
  (the per-tick decode off the commit path, the tick rate decoupled from sync latency) landed.
- **Next bottlenecks:** host memory that grows to 6–8 GiB after slow joins or commits and is
  not released ([above](#after-1449-concurrent-claims-and-logouts)), admission of a join wave
  through the zone's runtime lock against the 32-unclaimed-session limit, projection bandwidth
  at about 0.5 Mbit/s per player at 60 Hz on the development host (32 Mbit/s for 64 players),
  and ack latency of up to two commits on a slow disk.
- **Per-player cost on the baseline at 60 Hz:** about 0.01 cores, 26 MiB and 0.5 Mbit/s down /
  13 kbit/s up. The durable host at 64 players used 0.4–0.7 cores in all.

## Not measured

- **256 players.** The development host already held 4.2 GiB at 64 crowd players, and the durable
  host up to 7.1 GiB on disk, which is not well under the 8 GiB cap, so 256 was not run.
- **A dedicated machine.** Every number comes from a workstation shared with other builds. Disk
  contention alone moved commit time by two orders of magnitude, so repeat the sweep on a quiet
  host before quoting absolute numbers. After #1449 no run had a quiet disk for its whole minute.
- **After #1449:** two zones, seam travel and a 10-minute soak at 60 Hz were not rerun.
- **Real networks and other providers.** Latency was simulated by the relay (fixed delay and
  random loss, no jitter or reordering). S3 was exercised through local RustFS, not a cloud
  provider, and there was no multi-machine topology, browser/WebRTC transport or authenticated
  accounts (claims were unauthenticated). Real deployment (#1355) is not covered.
- **Large-scale cross-zone travel.** Travel was measured between the Seam Test hosts, not between
  Greyhaven zones.
- **Grant integrity with real grants on the durable path** before #1449, as described under
  integrity above; after it, 352 profiles with earned progression were checked.

## Reproduce

```sh
scripts/load-capacity.py --memory-max 8G --out ../load-out --runs crowd:16 --runs dispersed:16 --runs crowd:64
scripts/load-capacity.py --memory-max 8G --host memory --out ../load-out-dev --runs crowd:16 --runs dispersed:64
scripts/load-capacity.py --memory-max 8G --out ../load-out-net --seconds 60 \
    --runs "crowd:8@delay=50,loss=0.02,churn=2" --runs "crowd:16@zones=2" --runs seam:8 --recovery 8
scripts/load-capacity.py --memory-max 8G --out ../load-out-soak --join-rate 0.5 --seconds 600 --runs crowd:8
scripts/load-capacity.py --summarize ../load-out*/summary.json
# after #1449: tmpfs and disk storage, serial commits, induced disk contention, recovery
scripts/load-capacity.py --memory-max 8G --storage tmpfs --out ../load-out-tmpfs --seconds 60 \
    --runs crowd:64 --runs dispersed:64 --runs crowd:64@window=0
scripts/load-capacity.py --memory-max 8G --out ../load-out-pipelined --seconds 60 \
    --runs crowd:32 --runs crowd:64 --runs dispersed:64 --runs crowd:64@window=0 --recovery 16
scripts/load-capacity.py --memory-max 8G --out ../load-out-contention --seconds 60 \
    --runs crowd:32@contention=1 --runs crowd:32@window=0,contention=1 --runs crowd:32@contention=1,window=2000
# concurrent claims and logouts: disk, contention, a 64-player join and logout wave, recovery
scripts/load-capacity.py --memory-max 8G --out ../load-out-claims --seconds 60 --runs crowd:64 --runs dispersed:64
scripts/load-capacity.py --memory-max 8G --out ../load-out-claims-contention --seconds 60 --runs crowd:64@contention=1
scripts/load-capacity.py --memory-max 8G --out ../load-out-claims-wave --seconds 60 --join-rate 64 --runs crowd:64
scripts/load-capacity.py --memory-max 8G --out ../load-out-claims-recovery --seconds 60 --runs crowd:16 --recovery 16
```

It needs Docker with compose, a Rust toolchain and openssl; no GPU or bundles. Run it on a quiet
machine with at least 10 GiB available.
