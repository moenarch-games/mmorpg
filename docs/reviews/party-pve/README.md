# Client-coordinated party PvE against authoritative server simulation (#1512)

**Verdict: keep the baseline.** Client coordination of an isolated ordinary PvE fight saves no
zone simulation work, and verifying it costs more. It stays safe under every fault tried, but
there is nothing to adopt (Atlas 1.1.i1512). The zone still steps the whole fight every tick.
Coordination changes zone step work by ×1.00–1.10, and full replay verification raises it to
×1.68–1.85. Coordination only saves projections to party members. In every case, the extra
traffic and latency cost more than that saving:

- Predicting ahead of the zone disagrees with it in 5–12 % of confirmations. Each disagreement
  resynchronises the coordinator with the zone's state, about 40 KB per resync.
- The coordinator streams the fight to its peers.
- Confirmation arrives 30–90 ms later than in the baseline.

Only the coordinator's own inputs feel faster, and production already gives a solo fight against
one wolf that feedback (#1514).

Wall-clock times come from one shared 16-core workstation while another worker profiled the
browser (load average 1.4–3.5 during the final matrix). They are supporting evidence, never
gates (Atlas 7.1.i1256). The comparison rests on the deterministic counters, which every
repeat reproduced exactly.

## What ran

The tool was removed after the experiment (#2023); commit `07e15932` is the last one with it.
`mmorpg-scenario party-pve` (`crates/mmorpg-scenarios/src/party_pve.rs`) drove the hosted zone
composition the `bots` runner uses: Greyhaven through `ZoneGameServerAdapter` in `game-server`'s
`MatchRuntime`, with replay capture. It built no other simulation.

- **Fight.** One, two or five level 4 Wardens fight the Eastwater Fen pack.
  The current runner equips the Worn Dagger from the starter bag and taps the basic attack
  towards each wolf. Its chain avoids forced movement, which ends an isolated claim.
  The measurements below predate the change to four-slot combat. The pack is three
  level 2 timber wolves inside one assist radius on a level, clear meadow (#932). The members
  hold the party view the party service would submit (`party::party_input`, ADR 0008), so
  `ZoneSimulation::claimed_encounter` (#1513) classifies the fight as one isolated party claim.
- **Identical inputs.** One script is recorded per party size from a zero-latency run, in which
  each member closes on its wolf and swings. Every mode and round trip replays the script
  unchanged. Commands reach the zone `ceil(RTT/2)` ticks after they are sent, and projections
  reach clients after the same delay (60 Hz). When a delayed fight outlasts the script, both
  modes finish it with the same recording policy, acting on what each client is shown. The
  reports count those `tail_commands`:
  - party of 5, candidate: 19–24;
  - solo at 150 ms, baseline: 3;
  - every other run: 0 or 1.
- **Baseline** is production. Every command applies when it arrives, the zone steps every tick,
  and every member gets a projection every tick.
- **Candidate** grants coordination at a 100 ms batch boundary, once the zone classifies the
  fight as an isolated claim of the party whose members are all connected:
  - The zone sends the leader's client its canonical state. That client runs the fight in its
    own `ZoneSimulation`, applying its inputs and its peers' inputs as they reach it (the peer
    link has the same RTT). It streams its predicted projections to the peers.
  - Members send their commands to the zone in one batch per window. Each batch header names
    the content revision and the member's last sent sequence, so an empty window is a
    heartbeat.
  - The zone confirms the party once per window instead of every tick.
  - The zone still applies each command when it arrives, on its own present timeline. It owns
    RNG, health, death and rewards, and it never reads a client's state, timestamp, proposed
    damage or claim.
  - With replay verification on (the default), a shadow zone restored at the grant
    re-simulates each window's accepted commands, and the digests of the two zones are
    compared.
  - When the coordinator's confirmed outcome differs from the zone's, the coordinator
    resynchronises from the zone's state and re-simulates its inputs since.
  - The zone falls back to the baseline for the rest of the fight when any of these happens:
    a contested claim, a disconnected participant, a rejected command, a reordered command, a
    missing command (a hole in the batch's sequence or behind its heartbeat), a content
    mismatch, a replay mismatch or host recovery.
- **Faults** run on the candidate with parties of 2 and 5 at 100 ms. Each faulted run is checked
  against the clean candidate run.
- **Checks.** Every run ends with `game_server::replay::verify_replay` over the authoritative log
  into a fresh zone. Every faulted run must also show the expected fallback, and no member may
  end above the clean run's level and experience.

The script and the runner are in the experiment tool only: no host, client or browser build has
a switch for it.

## Results

Deterministic counters for one fight. `B` is the baseline and `C` the candidate. **Zone step**
sums the zone's `ZoneTickWork` visits from the first command until the fight has been over for
2 s: creature AI evaluations, creature visits, physics visited, moved and mover-pair counts, and
the combat steps the playtest diagnostics sample (#1496: player swings and casts advanced,
projectiles advanced, damage applications). **Server bytes** are projections to the party, commands and batch headers, and the
candidate's state seeds and resyncs. **Peer** bytes are those the coordinator sends and
receives. Latencies are means over every scripted command, in milliseconds.

| Party | RTT | Zone step C/B | With replay | Party projections B → C | Server bytes C/B | Peer bytes | Feedback B → C | Confirmation B → C | Outcome corrections |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 50 | ×1.003 | ×1.851 | 1,273 → 378 | ×1.50 | 0 | 83 → 24 | 83 → 171 | 9 / 179 |
| 1 | 100 | ×1.003 | ×1.846 | 1,273 → 383 | ×2.32 | 0 | 117 → 28 | 117 → 190 | 16 / 178 |
| 1 | 150 | ×0.999 | ×1.839 | 1,278 → 383 | ×2.31 | 0 | 183 → 35 | 183 → 227 | 16 / 178 |
| 2 | 50 | ×1.000 | ×1.741 | 1,524 → 584 | ×1.05 | 336 KB | 83 → 64 | 83 → 164 | 6 / 93 |
| 2 | 100 | ×1.007 | ×1.747 | 1,524 → 596 | ×1.47 | 336 KB | 117 → 87 | 117 → 180 | 11 / 93 |
| 2 | 150 | ×1.008 | ×1.750 | 1,524 → 596 | ×1.39 | 336 KB | 183 → 134 | 183 → 221 | 10 / 93 |
| 5 | 50 | ×1.087 | ×1.684 | 2,015 → 1,190 | ×0.83 | 741 KB | 83 → 80 | 83 → 156 | 3 / 39 |
| 5 | 100 | ×1.103 | ×1.699 | 2,015 → 1,220 | ×0.84 | 743 KB | 117 → 110 | 117 → 173 | 3 / 39 |
| 5 | 150 | ×1.103 | ×1.699 | 2,015 → 1,220 | ×0.89 | 744 KB | 183 → 172 | 183 → 215 | 4 / 39 |

In all nine cases the rewards were equivalent: each member's level, experience and copper, and
per wolf whether it died and which members may claim it. Each of the three repeats reproduced
every deterministic counter. The zone encodes its whole canonical state every tick in both modes
for replay (about 40 KB per tick, 17–52 MB per fight). That encoding is internal and the same
in both modes, so it is not in the table.

Wall clock for a fight at 100 ms, median of three runs:

| Party | Zone host B → C | Shadow replay | Coordinator client |
| --- | --- | --- | --- |
| 1 | 832 → 830 ms | 647 ms | 2,431 ms |
| 2 | 482 → 480 ms | 414 ms | 1,648 ms |
| 5 | 237 → 276 ms | 172 ms | 512 ms |

- The zone host column covers commands, the step, projections, classification and seed encoding.
- The shadow column is the replay restore, its steps and the digest checks.
- The coordinator's work is its local simulation, resyncs, re-simulation and peer projections.
- Restoring its local zone grew the process by about 156 MiB the first time. That is a whole
  Greyhaven `ZoneSimulation` with its physics world. Later restores reused allocator memory, so
  their growth reads as 0.

### Faults

Both party sizes passed every fault. The authoritative log replayed to the run's final state
every time, and no member ended above the clean fight's progression.

| Fault | Zone's response | Fault → per-tick confirmations again |
| --- | --- | --- |
| Tampered batch (corrupted command) | Rejects the command, then falls back: *rejected command* | 9 ticks |
| Missing batch | Sees the hole at the member's next batch, then falls back: *missing commands* | 15 ticks |
| Reordered batch | Applies the newest command, refuses the stale ones, then falls back: *reordered commands* | 9 ticks |
| Duplicate batch | Ignores the repeat as stale; no fallback | Same history as the clean fight |
| Colluding coordinator and member | Drops their claimed kills unread. The forged pack (wolves at 1 health) stays on the coordinator's client and causes a resync at every confirmation | Party of 2: same history; party of 5: the forged views changed the colluders' later inputs, and only those inputs counted |
| Third party strikes a pack wolf | Sees the claim contested, then falls back: *contested* | 24 ticks after the strike |
| Coordinator disconnects (reconnects 2 s later) | Sees a participant disconnected, then falls back: *participant disconnected* | 8 ticks |
| Host freezes and recovers mid-fight | Ends coordination, which is host state, not canonical; clients resume their sessions: *host recovery* | 3 ticks |

## Why the zone saves nothing

1. **One writer on the present timeline.** The zone applies each input when it arrives, never
   at a client's timestamp (#1508, Atlas 1.1.1, 5.9.i680-4). The fight's creatures live in the
   zone's one physics step with everyone else. The zone cannot leave them for a later batch
   without rewinding or a second writer, so coordination leaves step work unchanged. The ×1.10
   for five members is the fight itself lasting longer, because batching delays inputs.
2. **Verification is simulation.** The zone accepts no client state, damage or outcome, so
   verifying a batch means simulating it again. A full shadow replay adds 68–85 % step work,
   plus a zone restore for each coordinated fight. A cheaper check would have to trust
   something a client produced.
3. **Prediction ahead of a present-timeline zone diverges.** The coordinator applies inputs as
   they reach it. The zone applies them up to a window later, so wolves move and bite
   differently.
   - Between 5 % and 12 % of confirmations disagree on a health or a death. No
     encounter-scoped state format exists, so each resync is the zone's whole canonical state
     (about 40 KB).
   - For one or two members, resyncs outweigh the projections saved (server bytes ×1.05–2.32).
   - For five members the zone sends 11–17 % fewer bytes. The coordinator then uploads about
     740 KB per fight to its peers, more than the roughly 310 KB the zone saved.
4. **Latency moves, but does not shrink for the party.** Only the coordinator's own inputs feel
   immediate (solo 24–35 ms against 83–183 ms). The same feedback for a solo fight against one
   wolf already exists without coordination (#1514, Atlas 5.9.i1514). Members' inputs still
   make a peer round trip, so five members gain only 4–12 ms. Every member's authoritative
   confirmation arrives 30–90 ms later: the batch window plus the confirmation cadence.
5. **Clients pay for it.** The coordinator holds a whole zone simulation (about 156 MiB). Per
   fight it spends 0.5–2.5 s of CPU, more than the zone host spent on the same fight.

Two directions could keep the projection saving without moving authority to clients. Neither
was built or measured:

- a lower confirmation cadence for a party's isolated fight, decided by the zone alone;
- an encounter-scoped state format, which any later coordination design would need first.

## Limits

- The network is modelled in-process: a fixed one-way delay of half the round trip, rounded up
  to ticks, with no jitter or loss beyond the injected faults. The peer link has the same RTT
  as the zone.
- One pack, Warden sword swings only, a 100 ms batch window, and one coordinator that applies
  every input as soon as it arrives.
- A coordinator that applied inputs at the tick the zone would apply them would not disagree
  with the zone. It would then gain no latency over the baseline, so it was not run.
- Corrections are counted on the coordinator's client only; peers' presentation is not scored.

## Reproduce

Check out `07e15932` first; later commits no longer have the tool.

```sh
cargo build --release -p mmorpg-scenarios --locked
target/release/mmorpg-scenario party-pve --party 1,2,5 --rtt 50,100,150 --repeats 3 --faults --out artifacts/party-pve.jsonl
jq -c 'select(.type=="comparison" or .type=="fault")' artifacts/party-pve.jsonl > docs/reviews/party-pve/results.jsonl
cargo test -p mmorpg-scenarios --locked --test party_pve   # party of 2 at 100 ms: equivalence and every fault
```

The tool prints one line per comparison and fault to stderr, and writes every run as JSON to
`--out`. It exits 1 if a comparison is not repeatable, rewards are not equivalent, or a fault
verdict fails. A full matrix took about 3 minutes on the machine above.
[`results.jsonl`](results.jsonl) holds the comparison and fault lines of the run reported here.
`--no-replay-verify` drops the shadow zone and the closing replay verification of
fault-free runs.
