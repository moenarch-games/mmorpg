# Greyhaven host capacity: sustained multiplayer load (#1359)

**Verdict: the durable Greyhaven host has no verified safe capacity on this build.** With the
deployment's storage (PostgreSQL primary, a streaming standby every commit waits for, S3
checkpoints), one Greyhaven Vale zone serves **3–7.6 ticks per second instead of 60** at every
population measured, from 8 players up to 64. The configured player bound is no evidence of
capacity. Under that overload the host stayed bounded and authoritative. Every committed profile
checked (104) equalled what its player was last shown, though none had earned progression yet. A
killed host recovered at exactly its last committed tick, and the journal, checkpoints, command
backlog and memory stayed within limits. Real-time play needs the two bottlenecks below removed
first; then this harness measures the next limit.

Timings here are wall-clock evidence from one shared workstation, never gates (Atlas 7.1.i1256).
The deterministic contracts stay in `.performance/contract.json` and the scenario tests, and
`.performance/runtime.json` gains no budget from this report.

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

- **Safe capacity today: none at the 60 Hz contract.** A durable Greyhaven world serves 3–7 Hz
  for any population, and a real-time invited world on this build would feel broken from its
  first player. It stays correct under that overload; it is not playable.
- **Fix next:** take the per-tick zone decode off the commit path, for example by having the
  simulation hand the storage worker the character records it already holds, or by capturing
  only the characters that changed. Then decouple the tick rate from sync latency, for example by
  confirming replication for a batch of ticks or pipelining commits behind the publication gate,
  without publishing anything uncommitted. Both changes belong to `mmorpg-game-server` and
  game-server's gate and keep the fencing and recovery contracts above.
- **Next bottlenecks after that,** from the development-host baseline: memory at about 26 MiB per
  player (a 256-player zone would need roughly 7 GiB), projection bandwidth at about 0.5 Mbit/s
  per player at 60 Hz (32 Mbit/s for 64 players), and serialized admission.
- **Per-player cost on the baseline at 60 Hz:** about 0.01 cores, 26 MiB and 0.5 Mbit/s down /
  13 kbit/s up. Durable cost per player cannot be stated until a zone sustains 60 Hz.

## Not measured

- **256 players on this build.** The development host already held 4.2 GiB at 64 crowd players,
  which is not well under the 8 GiB cap, so 256 was not run. A durable 256-player run would only
  repeat the 3–7 Hz result.
- **A dedicated machine.** Every number comes from a workstation shared with other builds. Disk
  contention alone moved commit time by two orders of magnitude, so repeat the sweep on a quiet
  host before quoting absolute numbers.
- **Real networks and other providers.** Latency was simulated by the relay (fixed delay and
  random loss, no jitter or reordering). S3 was exercised through local RustFS, not a cloud
  provider, and there was no multi-machine topology, browser/WebRTC transport or authenticated
  accounts (claims were unauthenticated). Real deployment (#1355) is not covered.
- **Large-scale cross-zone travel.** Travel was measured between the Seam Test hosts, not between
  Greyhaven zones.
- **Grant integrity with real grants on the durable path,** as described under integrity above.

## Reproduce

```sh
scripts/load-capacity.py --memory-max 8G --out ../load-out --runs crowd:16 --runs dispersed:16 --runs crowd:64
scripts/load-capacity.py --memory-max 8G --host memory --out ../load-out-dev --runs crowd:16 --runs dispersed:64
scripts/load-capacity.py --memory-max 8G --out ../load-out-net --seconds 60 \
    --runs "crowd:8@delay=50,loss=0.02,churn=2" --runs "crowd:16@zones=2" --runs seam:8 --recovery 8
scripts/load-capacity.py --memory-max 8G --out ../load-out-soak --join-rate 0.5 --seconds 600 --runs crowd:8
scripts/load-capacity.py --summarize ../load-out*/summary.json
```

It needs Docker with compose, a Rust toolchain and openssl; no GPU or bundles. Run it on a quiet
machine with at least 10 GiB available.
