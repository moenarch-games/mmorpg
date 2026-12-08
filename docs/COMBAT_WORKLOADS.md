# Greyhaven combat workload budgets

Issue #26 measures complete zone composition with fixed commands, horizons and
content. It complements the player-only [interest workloads](INTEREST_WORKLOADS.md). It introduces no new
combat rules, capacity claim or wall-clock correctness gate.

```sh
cargo run -p mmorpg-protocol --example combat_workload --locked
cargo test -p mmorpg-core --test zone --locked workload_stats::
cargo test -p mmorpg-protocol --test combat_workload --locked
```

The example emits four JSON lines under `mmorpg.combat-workload/v1`, including core
and wire versions, the content revision/fingerprint, operation counts, encoded
bytes and a diagnostic trace checksum. The example and regression gate use the
same fixture/measurement module under protocol test support, outside production.

Every fixture runs all of Greyhaven's living creatures, NPCs and static colliders for
360 completed ticks (6 seconds of simulation at 60 Hz). Initialization is outside
the counts. `vale-idle-16` admits 16 stationary players on the plaza; creature AI
and wandering remain active, so this is an idle-player control rather than an idle
physics world. The 8/32-player fighting fixtures distribute players in pairs across a
pinned list of 16 fight spawns (`FIGHT_SPAWNS` in `greyhaven_workload.rs`, #960): level 1–2
wolves, boars and rats of Wolfrun Woods, Millbrook Farm and Hollowpine Reach, which a pair of
level 1 bots kills within the horizon (a lone bot does not). Bots are not
sampled from the whole spawn table, so content added elsewhere moves no bot and no counter;
a change to one of those spawns, or to the ground around its slot, still does. The
64-player control concentrates them beside the
six farm rats to exercise crowded discovery and budget packing; its bots are level 2
(`CROWD_LEVEL`), since only the one or two beside each rat reach it and at level 1 none
kills it within the horizon with the tougher creatures (#1765) and movement ramps (#1763).
Initial player
positions come from a validated canonical fixture, not a new gameplay teleport.

Fighting bots select the nearest living creature every 60 ticks in stable ID
order, start attacking, or release spirit when dead. Core decides whether those
intents are valid. At ticks 31 and 36 they jump/run briefly and stop. The fixed
horizon includes successful blows, refused intents, deaths and continued AI. The
tests require actual damage and death feedback, so silently dropping combat or
shortening the script cannot produce an apparently cheaper passing workload.

Each measured zone has an independently constructed replay with the same content,
zone seed and ordered commands. At tick 180 the replay is destroyed and restored
through canonical recovery. Canonical bytes and every packed player projection
must match directly after every tick, including all 180 ticks after restoration.
Decoding also checks the tick, viewer, events and packed entity prefix. A second
cold run must reproduce every count and the trace checksum. The checksum is
FNV-1a over length-prefixed canonical/projection records; direct byte comparisons
establish parity, not checksum equality alone.

## Counters and cost model

`ZoneSimulation::tick_work()` describes the latest attempted tick. It counts each
creature AI decision actually made, including idle decisions (asleep and between-decision
creatures make none, #814), and retains the successful
engine step's `StepStats` without duplicating physics instrumentation. A failed
physics step supplies no successful report. Counters start at zero on construction
or recovery and never enter canonical state, RNG, commands or projections.

The harness aggregates AI evaluations and engine-reported admitted body counts,
dynamic bodies, staged bodies, broad-phase pair checks, TOI tests and contact
resolutions. Body visits are the sum of admitted bodies per step, not an allocation
or exact-test metric. Interest maintenance inspections come from core's existing
counter. One projection is produced for every player every tick; candidate tests,
packed entity counts, event records, total bytes and largest payload are measured
at that publication boundary. Damage/death records count player-scoped feedback,
including copies observed by different recipients; they are not unique world events.

AI decisions and controller/maintenance scans grow with living creatures and
players. Physics work also depends on motion and nearby contact pairs; the
translational engine currently stages all admitted bodies on these active worlds.
Projection work grows with recipients and nearby candidates, becoming quadratic
in crowded populations despite the output cap. Encoding grows with packed records
and feedback, bounded per projection by 1,077 bytes. No throughput or memory result
is inferred from those distinct counters.

## Initial v1 ceilings

The deterministic gate allows counts to decrease. Increasing a ceiling requires
reviewing the changed workload, mechanics or performance cost, alongside replay
and recovery acceptance. The complete ceilings live in the protocol test.

The physics counters are the game bodies each step visits (`StepStats`: every
moving body and platform; static colliders are reached only through the backend's
query tree, #895). The table below records the ceilings as they stood at snapshot v28
and content revision 21 (the expanded valley, hills and Greyfang cave of #159, the
breakable props of #288, the hill ogre of #297, the mill hoist, dock and ramps of #56/#59,
the Redbrand watch post of #305 and Millbrook's two heavy crates of #58; creatures route
around walls, #307), when the physics counters were still Rapier's (#271), before Physics
Engine replaced it in production (#648). The protocol test holds the current ceilings:

| Workload | AI decisions | Physics body visits | Projection candidates | Total projection bytes |
| --- | ---: | ---: | ---: | ---: |
| vale-idle-16 | 27,000 | 442,800 | 220,128 | 4,220,208 |
| vale-fights-8 | 27,000 | 439,920 | 79,197 | 1,328,344 |
| vale-fights-32 | 27,000 | 448,560 | 386,013 | 6,437,919 |
| vale-crowded-fights-64 | 25,986 | 459,066 | 2,208,874 | 24,458,435 |

The crowded case fills the byte budget (1,076 of 1,077 bytes) and publishes 23,040 projections;
its lower AI total reflects killed creatures, not reduced evaluation frequency.
Exact completion/projection counts and workload-specific combat controls accompany
the ceilings.
Existing scenario/protocol golden fixtures remain unchanged.

Evidence baseline: consumer `676fab2632c209bdaffc9ac0cdce376acb32f484`, physics-engine
`0baf3411419fc250273caec24d64654cb30c28ec`, Rust 1.98.1, native debug profile,
Greyhaven revision 3, core/wire version 5, committed `Cargo.lock` unchanged. The
workload has no clock, network or GPU dependency. It runs in the ordinary workspace
test gate; native/WASM builds continue to use the same Rust authority. Counts are
integer operations and byte lengths, not timings. Resolved shared convention
sourceRevision: `46d8793bb3034326561f876dcc67dbaa5aa1e432`.

Snapshot v6 adds eight self bytes for durable XP. The same 1,077-byte budget
now has a largest attainable 1,071-byte payload. Recovery/replay and workload
ceilings still cover complete ticks; historical v5 byte observations above
remain identified as the original #26 baseline. Physics semantics are unchanged.

The v6 byte ceiling adds at most eight bytes per completed recipient projection
to the reviewed v5 ceiling. Every AI, physics, maintenance and candidate counter
remains identical on these four fixtures. Measured v5 → v6 publication totals:
idle-16 3,204,720 → 3,250,800; fights-8 981,271 → 1,004,311; fights-32
5,406,543 → 5,498,703; crowded-64 24,499,402 → 24,671,752. The crowded
fixture packs 570 fewer lower-priority entity records under the unchanged budget;
its events and work counts are retained. No physics or gameplay-work ceiling rises.


Snapshot v7 adds nine bytes per projection for inventory revision/presence and a
64-byte bag sheet on admission, changes and every tenth tick. These fixtures do
not move bags, so 36 sheets are published per recipient over 360 ticks. The byte
ceiling adds precisely this deterministic overhead; every AI, physics,
maintenance, candidate and combat-event count remains unchanged from v6. The
content identity changes to Greyhaven revision 4 (catalog/grant included), while
its declared RNG seed preserves the revision-3 random stream.

| Workload | v6 projection bytes | v7 projection bytes | Largest v7 bytes |
| --- | ---: | ---: | ---: |
| vale-idle-16 | 3,250,800 | 3,339,504 | 640 |
| vale-fights-8 | 1,004,311 | 1,048,663 | 535 |
| vale-fights-32 | 5,498,703 | 5,676,111 | 745 |
| vale-crowded-fights-64 | 24,671,752 | 24,409,546 | 1,074 |

The crowded fixture packs 29,382 fewer lower-priority entities because bag sheets
share the unchanged 1,077-byte budget. Feedback records are retained. Recovery,
packed/reference parity and a second cold run still compare all 360 ticks; the
new inventory-resume scenario separately covers bag mutation and reconnect.

## Corpse authority v8 evidence

Greyhaven revision 5 (`5dcb5d3b46dc5451`) binds loot catalog revision 1. Snapshot
v8 adds five fixed projection bytes (copper and loot presence); selected eligible
corpse sheets add at most 21 bytes. The harness counts `loot_sheets` at publication
without adding simulation instrumentation. The regression ceiling is the reviewed
v5 byte ceiling plus `22 × players × ticks`, periodic `64 × players × (ticks/10)`
bag bytes, and `21 × loot_sheets`. The 22 bytes comprise XP (8), bag metadata (9),
and copper/loot presence (5). No AI, physics, maintenance or candidate ceiling rises.

| Workload | v8 projection bytes | Largest bytes | Loot sheets | Trace checksum |
| --- | ---: | ---: | ---: | --- |
| vale-idle-16 | 3,368,304 | 645 | 0 | `ceaa4c5dce374e6b` |
| vale-fights-8 | 1,063,063 | 540 | 0 | `4c28fa5d12f05fd7` |
| vale-fights-32 | 5,733,711 | 750 | 0 | `5698a273cac7c388` |
| vale-crowded-fights-64 | 24,512,590 | 1,071 | 240 | `dd796457fec68c20` |

All physical work counters and damage/death counts match v7. Each v8 replay and
canonical recovery continuation matches raw canonical and packed projection bytes
for all 360 ticks; a second run reproduces counters/checksums. Schema/content
identity and the new sections change raw hashes across versions, so this is not
a claim of byte parity between v7 and v8. Separate normalized state comparisons
verify that reward generation preserves the AI/combat RNG and existing mechanics.
The hosted wolf hunt still dies at tick 912 with the same combat state.

## Classes and abilities v9 evidence

Greyhaven revision 6 (`19e2d33bf767bf2f`) binds ability catalog revision 1 and
keeps the AI/combat seed. Snapshot v9 adds 23 fixed projection bytes (class,
resource, global cooldown, two cast records, three list counts); these fixtures
never choose a class, so no cooldown or aura records follow, and the byte
ceiling adds `23 × players × ticks`. Mirefin Lurkers now stop to cast Muck Bolt
and Redbrand Bandits Crude Bandage, deliberately changing fights with them (owner
decision on #112): the spread fixtures meet more lurkers and bandits, so their
reviewed ceilings rise for broad-phase pairs (vale-fights-8 255,546; vale-fights-32
365,288), contacts (vale-fights-32 32,010) and projection candidates
(vale-fights-32 366,813). Wolf-only and rat-only fights are unchanged.

| Workload | v9 projection bytes | Largest bytes | Loot sheets | Trace checksum |
| --- | ---: | ---: | ---: | --- |
| vale-idle-16 | 3,500,784 | 668 | 0 | `97e8b92ba1d47dfb` |
| vale-fights-8 | 1,122,324 | 563 | 0 | `3e3db4867aeef952` |
| vale-fights-32 | 5,977,342 | 773 | 0 | `96887014c967c0c5` |
| vale-crowded-fights-64 | 24,558,670 | 1,073 | 240 | `aebe72b8335c68ff` |

## Equipment v10 evidence

Greyhaven revision 7 (`5a8f35c63f4c8849`) binds item and loot catalog revision 2
and keeps the AI/combat seed. Snapshot v10 adds the four-byte melee damage range
to every projection and 20 equipment and stat bytes to every self sheet, so the
byte ceiling adds `4 × players × ticks + 20 × players × ticks / 10`. These
fixtures never equip anything; gear changes only humanoid item drops, which draw
from the separate loot stream, so AI, physics, pair, contact and candidate
counters are unchanged. The crowded fixture now fills the 1,077-byte budget.

| Workload | v10 projection bytes | Largest bytes | Loot sheets | Trace checksum |
| --- | ---: | ---: | ---: | --- |
| vale-idle-16 | 3,535,344 | 692 | 0 | `af6007e80e52364f` |
| vale-fights-8 | 1,139,604 | 587 | 0 | `fe0ce4c90e6b0c3e` |
| vale-fights-32 | 6,046,462 | 797 | 0 | `a116019184e7b509` |
| vale-crowded-fights-64 | 24,648,526 | 1,077 | 240 | `d59b3e8e96cc73e2` |

Validation uses locked dependencies, Rust 1.98.1 and the unchanged pinned physics
engine. Shared convention sourceRevision is
`46d8793bb3034326561f876dcc67dbaa5aa1e432`.

### Authored landscape and primary Engine integration (#644)

The combined authored stack adds 580 fixed collision bodies, including eight mill-gallery
pieces, and clears seven intersecting trunks at the moved shore/shrine: a net 206,280
additional body visits across each 360-tick workload. The existing `combat_workload`
example on content `a5dfc46910e7f7fd` records the updated ceilings below.
Navigation now queries the actual unit capsule against authored geometry; no bounding-box
substitute is used for meshes or hulls. The example verifies deterministic replay and recovery.

| Workload | AI evaluations | Body visits | Projection candidates | Encoded bytes |
| --- | ---: | ---: | ---: | ---: |
| vale-idle-16 | 29,160 | 1,105,560 | 288,000 | 6,076,832 |
| vale-fights-8 | 29,160 | 1,102,680 | 93,060 | 1,788,549 |
| vale-fights-32 | 29,160 | 1,111,320 | 424,719 | 7,865,487 |
| vale-crowded-fights-64 | 28,804 | 1,122,484 | 2,323,474 | 24,276,762 |

These are deterministic operation/byte counts, not timings. Existing combat, per-datagram,
replay and recovery assertions remain in place.

### Authored woodland and hideout content (#644)

The western/northern canopy and north-side Redbrand camp add 534 net fixed bodies
relative to the preceding recorded #644 ceiling: 192,240 admitted-body visits over
360 ticks. The existing workload example records 1,297,800 / 1,294,920 / 1,303,560 /
1,314,724 physics body visits in fixture order at content `8530ed47ef06f0f8`.
AI evaluations, projection candidates and encoded bytes remain unchanged. All four
runs retain exact replay/recovery parity. This updates the existing content-cost
baseline; it makes no frame-time claim and adds no new gate.

The ridge trail now skirts Stillwater instead of crossing the lake. Its clearance admits
five additional trunks (1,800 visits per 360 ticks). At combined content `3c33cc34fd844d63`,
the four workloads record 1,299,600 / 1,296,720 / 1,305,360 / 1,316,524 body visits.
AI, projection and byte counts remain unchanged; all four replay/recovery checks pass.
The same content contains 13,510 scenery props, within the updated existing 14,000-prop ceiling.

Moving the boar displaced by Stillwater onto dry woodland changes the content identity
to `64efad8a826eb508`. The four body/AI/candidate ceilings above are unchanged; fights-32
encodes 7,855,767 bytes (lower than its existing ceiling). Replay and recovery still agree.

The brook mill adds 16 net fixed bodies (5,760 visits per 360 ticks). At content
`9a8e9b17c7144f74`, the workloads record 1,305,360 / 1,302,480 / 1,311,120 /
1,322,284 body visits. AI, candidate and byte ceilings remain unchanged; all four
replay and recovery checks pass.

### Sleeping and paced creatures (#814)

An idle land creature with no player within 60 m sleeps: it makes no AI decision, its body
sits out the physics step (it still blocks others) and the interest index skips re-reading it.
An awake idle one decides on one tick in ten, staggered by creature ID. Fighting, evading,
trailing and rallying creatures, swimmers and raiders still decide every tick.

| Workload | AI evaluations | Dynamic body visits |
| --- | ---: | ---: |
| vale-idle-16 | 49,320 → 9,972 | 21,240 |
| vale-fights-8 | 49,320 → 15,673 | 35,213 |
| vale-fights-32 | 49,320 → 23,130 | 46,080 |
| vale-crowded-fights-64 | 48,964 → 12,146 | 37,804 |

In the idle workload the physics steps 21,240 moving bodies instead of 55,080.

Admitted-body counts are unchanged; the changed wandering moves fights-32's projection
candidates to 433,961. The AI ceilings are tightened to these counts; all four replay and
recovery checks pass.

### Static colliders out of the step count; ratchet headroom (#895)

The physics-engine step already visits only its moving bodies and platforms (indexes kept on
add and remove, #666); static colliders are reached through the engine's query tree when a
move sweeps past them, and the tree is built once, on the first step after the static world
changes. The physics body visit counter, however, summed every admitted body each step, so
every new prop raised it by 360 per workload. It now sums `StepStats::visited`, the bodies
the step itself visited (moving bodies, asleep ones included, and platforms); `bodies` keeps
the admitted count for the A/B example. The diagnostic Rapier arm reports the same count,
though it still copies its fixed world into each step.

| Workload | Physics body visits |
| --- | ---: |
| vale-idle-16 | 5,137,560 → 85,680 |
| vale-fights-8 | 5,134,680 → 82,800 |
| vale-fights-32 | 5,143,320 → 91,440 |
| vale-crowded-fights-64 | 5,154,372 → 102,492 |

The protocol test now records measured counts and allows 5 % above each before failing, so
ordinary content additions pass while a real regression still fails. When a reviewed change
moves a counter past that headroom, re-record its row from the `combat_workload` example;
re-record after a welcome decrease too, to keep the gate tight. AI, candidate and byte rows
were re-recorded at their current counts; replay and recovery parity hold.

### Active creatures only (#1086)

Creatures live in one `Vec` in ID order (`creature_store`). Each per-tick creature system
(decisions, swings, casts, auras, corpse timers) holds one bit per creature and visits only
the creatures whose bit is set. Every mutable access to a creature sets all of its bits; a
system clears a bit only after a visit that left the creature quiet by that system's own rule,
so skipping it changes nothing. A sleeping creature keeps its decision bit clear until it
changes, a player comes into its wake cells (the pace's own test, run from each player's cell
over a grid of resting creatures) or something changes its asleep body (the physics world
logs those, `World::take_disturbed_sleepers`). Systems read before they write, so a tick that
changes no creature keeps the store's stamp and the threatened-player cache. Interest queries
on the tick's hot paths fill reused buffers (`InterestIndex::near_into` over a flat cell grid).
`ZoneSimulation::visit_every_creature` restores the old every-creature visits; the
`creature_activity` test runs Greyhaven's fights and players walking across the vale against
it tick for tick, canonical state and projections alike. No workload output, trace or fixture
changed. The `creature-tick` operation in `.performance/contract.json` holds the bounds:

| Sleepers / fighters | Creature visits | Warm tick allocations |
| --- | ---: | ---: |
| 64 / 4 | 340 → 20 | 282 → 18 |
| 128 / 4 | 660 → 20 | 617 → 18 |
| 256 / 4 | 1,300 → 20 | 1,265 → 18 |
| 256 / 16 | 1,360 → 80 | 1,280 → 30 |

Visits before #1086 are five systems times every creature; allocations come from a counting
allocator around `advance_tick` (`crates/mmorpg-core/tests/support/creature_tick.rs`).


## Outpost practice (#1516)

The host supplies the player’s eligible yard pose. Native and browser clients
run the same core combat steps for a disposable range with three dummy bodies.
Only the trainee sees the effects and journal. The work contract measures the
eight-tick catch-up cap, five-second damage window and eight recent attacks.

The hosted browser acceptance exercises the existing HUD, three targets,
a miss, resets, independent practice and exit. It saves the HUD capture and
transport evidence under `artifacts/browser-online/`.

```sh
MMORPG_SMOKE_RENDERER=webgl2 uv run --with playwright scripts/smoke-browser-online.py OnlineAcceptance.test_outpost_practice_keeps_the_hud_and_combat_private
MMORPG_SMOKE_RENDERER=webgpu uv run --with playwright scripts/smoke-browser-online.py OnlineAcceptance.test_outpost_practice_keeps_the_hud_and_combat_private
```

The native transport test can save its client projection for the existing
offscreen HUD review. Use a disposable destination outside the workspace.

```sh
export MMORPG_NATIVE_TRAINING_SNAPSHOT="$(mktemp)"
cargo test -p mmorpg-client --test client --locked outpost_practice_keeps_the_native_session
MMORPG_SMOKE_FRAME_DIR=artifacts/training-native cargo test -p mmorpg-client --lib --locked the_egui_interface_paints_over_the_native_world -- --ignored
```

## Hosted solo sword feedback

Combat prediction uses the client's existing movement state, one projected wolf, and at most
one pending strike. It queries the same standing trace or timed arc slice the zone uses.
The server rolls and resolves the actual outcome. The client's current health estimate stays above
zero for a living creature, and the next ordered projection settles the estimate. The prediction
makes no extra calls to the host and performs no server work on behalf of it.

The deterministic `prediction_work` example emits the observations and contact queries under
`own-movement-prediction`. To compare real input-to-contact timing, build the browser production
bundle, then run each of these for `MMORPG_COMBAT_RTT_MS` set to 0, 50, 100 and 150. Repeat with
`MMORPG_BASELINE_COMBAT=1` for authority-only feedback. Both paths use the same local UDP delay
relay and an isolated Warden record near Greyhaven's ordinary Timber Wolf. Set `MMORPG_COMBAT_CASE` to `moving`, `miss`,
`denied`, `stale` or `dodge` for the other outcomes. `MMORPG_COMBAT_DUPLICATE=1` repeats real snapshot datagrams inside
the Chromium probe before it reconnects. Set `MMORPG_COMBAT_PROFILE=1` to include the existing browser frame profiler
in the trace.

```sh
cargo test --locked -p mmorpg-client --test client solo_combat::ordinary_solo -- --ignored --nocapture
MMORPG_SMOKE_RENDERER=webgl2 uv run --with playwright scripts/smoke-combat-prediction.py
```

The native trace prints the first local and confirmed impacts in milliseconds. The Chromium trace
in `artifacts/solo-combat/` includes the local estimate, projection events, final HP and Rage,
and the resumed identity. Compare like scenarios at the same added RTT and renderer. These measure
one local feedback path with a little extra client work. The server still runs the same combat and
publication steps.

## Directional combat marks (#1515)

The shared unit presenter keeps the weapon trail, the brief material burst, and the
fading surface mark distinct. Local practice and fixed-world contacts stay in the
viewer’s presentation. Ordinary melee uses the existing confirmed damage or block
alongside the strike report. Immediate reversible solo combat feedback still uses
the existing prediction and correction path.

Basic strikes reuse the sampled weapon trace and the private range's strike scale
and facing while winding up. Directed sweeps use the reported side and height
band to place the corresponding family trace. Practice marks fit the blade samples
against the authored dummy's broad body plus narrower approximations of its straw,
arms and plate. Other units attach to the presented body root and yaw, including
interpolated movement. A mark moves with the root through locomotion. Skinned limb
deformation, exact mesh projection across seams, spells, landings without a blade
trace, and arbitrary dynamic scenery materials are outside the surface fit.

A local whiff can hit fixed authored geometry without damage. The nearby query
uses the zone's collision meshes, exact rock hulls and a window of the real
heightfield. The material table covers terrain and selected wood and stone prop
families, plus the metal anvil on Greyhaven's smith bench. An uncovered surface
receives no mark. The world queries retain one blade-sized window and reuse it
for repeat strikes. The mark pool holds 32 marks for up to 3.2 seconds, fades
with age and culls at 26 metres. An absent target, large discontinuity, yard
stats reset or presenter reset clears the corresponding marks. Reduced motion
keeps the mark and suppresses its moving fragments.

Run the shared numeric checks and export the same real combat projections for
renderer review. Use a fresh recording directory for each run.

```sh
export MMORPG_COMBAT_MARK_RECORDINGS="$(mktemp -d)"
cargo test -p mmorpg-presentation --lib --locked combat_marks -- --nocapture
cargo test -p mmorpg-client --lib --locked combat_mark_shots -- --ignored
(cd web && bun run build)
uv run --with playwright scripts/review-shots.py --gpu --renderer webgl2 --combat-recordings "$MMORPG_COMBAT_MARK_RECORDINGS" --out artifacts/combat-marks/webgl2
uv run --with playwright scripts/review-shots.py --gpu --renderer webgpu --combat-recordings "$MMORPG_COMBAT_MARK_RECORDINGS" --out artifacts/combat-marks/webgpu
```

The `combat-mark-frame` operation in `.performance/contract.json` measures
blade samples, fixed-world queries and body setup, active marks, and draws
through the regular presentation work example.
