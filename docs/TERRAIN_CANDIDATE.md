# Terrain candidates and adopted refinements

An offline terrain candidate is a refinement of one named area's ground that the shared
`worldgen` generator bakes from the [geography fixture](GENERATION_FIXTURE.md) (#1394, campaign
#1392, Atlas 5.1.i1393). It is made for the owner to review: adopt it, adjust its settings or
masks, or reject it. Baking and reviewing adopt nothing: a candidate changes no file under
`content/`, and an ordinary build has the accepted ground and content revision. An approved
candidate is imported as content on purpose ([Adopted refinements](#adopted-refinements)). A new
candidate is baked from the accepted ground, which includes the refinements adopted before it,
unless it replaces one of them ([below](#replacing-an-adopted-refinement-delving-heights-candidate-2)).

The first candidate is Delving Heights; its review is in
[docs/reviews/delving-heights-terrain](reviews/delving-heights-terrain/README.md). The owner
adopted it as baked on 2026-12-02, asked for one adjusted candidate on 2026-12-07
([candidate 2](#replacing-an-adopted-refinement-delving-heights-candidate-2)) and adopted it the same day.

New candidates can be submitted to the existing [Production Studio terrain review](TERRAIN_REVIEW.md)
for landscape-first review, synchronized evidence comparison and exact-revision feedback.
Generation, authoritative physics checks and intentional adoption retain their existing owners.

## Bake one

Needs a checkout of [worldgen](https://github.com/moritzbrantner/worldgen) beside this repository.

```sh
uv run content/greyhaven/authoring/terrain_candidate.py --worldgen ../worldgen --out artifacts/terrain-candidate/delving-heights
```

The settings, seeds and area are saved in
`content/greyhaven/authoring/terrain-candidates/<name>.json` (`--spec`). Editing that file makes
another candidate. The command:

1. exports the area's fixture (`geography_fixture.py`, itself exported twice and compared);
2. has worldgen amplify it to 1 m (`amplify_fixture`), as a comparison surface only;
3. has worldgen erode it on the zone's own 4 m lattice (`erode_fixture --subdivision 1`) with the
   saved settings, twice, and refuses when the two bakes differ;
4. refuses a result that moves an exactly protected sample or the window's edge;
5. writes the candidate and its maps.

| Output | Content |
| --- | --- |
| `fixture/` | the fixture the candidate was made from |
| `amplified/`, `eroded/` | worldgen's artifacts, reports and diagnostic maps (slope, flow, sediment, changed area) |
| `candidate.bin` | the eroded ground as height offsets in centimetres over a block of the zone grid |
| `candidate.json` | identity: this repository's and worldgen's commits, the fixture fingerprint, the accepted content revision, the settings and seeds, output hashes, time, peak memory, bytes, checks and conflicts |
| `maps/` | matched maps of the unmodified, amplified and eroded surfaces: relief, slope classes, height deltas, protection and changed area, with area borders, roads, rivers and sites |

The output is generated and stays out of the repository.

### Any terrain zone (#2088)

The pipeline serves every terrain zone through the same commands. `--zone` names the zone by its
directory under `content/` (default `greyhaven`, `content/greyhaven/authoring/terrain_zone.py`):

```sh
uv run content/greyhaven/authoring/terrain_candidate.py --zone isendale --worldgen ../worldgen --out artifacts/terrain-candidate/isendale-ground-2
uv run content/greyhaven/authoring/terrain_candidate.py --zone isendale --check-adopted isendale-ground-2
```

Each zone keeps its own files: specs in `content/<zone>/authoring/terrain-candidates/`, its
protection policy in `content/<zone>/authoring/generation-protection.json` and its adopted
refinements in `content/<zone>/terrain-refinements/`. A spec names its zone as `zone` (Greyhaven
when it names none) and must match `--zone`. `candidate.json` records the zone, so `--verify`,
`--adopt` and a candidate build read it from the candidate's folder. Only Greyhaven's candidates
change the world on the ground (`world`, masonry). The waterside stage shapes natural and
perched reaches in any zone; a channel's `reaches` (such as `"Hagwater *"`) stands for every
reach volume of one designed river, and no reach raises a bank inside another where they meet.

On the Rust side every zone applies its adopted refinements through the same
`mmorpg_greyhaven::terrain_refinement::Refinements` (file format, record checks, fine patches,
the embedded candidate). The zone only lists its files: `greyhaven_vale/refinement.rs`'s and
`isendale.rs`'s `REFINEMENTS`. `terrain_zone::TerrainZone` names the zones for the fixture
exporter.

### Bake the saved workflow (#1738)

The offline graph in `content/greyhaven/authoring/terrain-candidates/refinement.workflow.json`
is a saved workflow-editor document. Build the workflow-editor and workflow-runner checkouts
with their repository build commands. Use a worldgen checkout with the `terrain_stage` example
and set `C` to a new output directory.

```sh
uv run content/greyhaven/authoring/terrain_candidate.py \
  --workflow --workflow-editor ../workflow-editor --workflow-runner ../workflow-runner \
  --spec content/greyhaven/authoring/terrain-candidates/delving-heights-2.json \
  --worldgen ../worldgen --out "$C"
```

The graph takes the captured height and protection layers, branches into a comparison-resolution
and a 4 m amplification, erodes the 4 m result, and packages both using the same quantization,
fine patches and diagnostics as the sequential bake. Amplification settings live on the graph
nodes. The spec supplies the preview subdivision, erosion settings and MMORPG packaging rules.
`--workflow PATH` selects another saved document with those terrain nodes. The game build and
Production Studio review still consume the ordinary candidate files.

Use `--fixture PATH` to replay the same historical geography file through both entry points. The
import checks the file's fingerprint, area and margin. A replacement spec needs fresh accepted and
unrefined exports, so it uses `--spec` with the fixture capture built into the bake. The original
adopted reference can be reproduced with its archived fixture and original producer revision.
The candidate still needs the build checks below for the content revision it targets.

`workflow/report.json` links the binary stages and diagnostic maps, and records executed-node
wall time, peak RSS in KiB, output body bytes, and the runner's reused and rerun node IDs. The
repeat reruns erosion and packaging, reusing verified inputs. `--rerun-from PREVIOUS` also reuses
upstream stages of a prior compatible candidate. Workflow or input changes, including erosion
settings, changed protection masks or a different producer executable, cause the runner to refuse
that replay. Omit `--rerun-from` to bake the edited inputs cleanly into another directory. The
candidate directory is published only after both passes and all packaging checks succeed.

The initial comparison with matching inputs produced identical candidate bytes, stage artifacts
and maps through both paths. The original fixture yielded `3de14fb8d4c2512a…`; the replacement
spec yielded `454cd41b36b91a6e…`. All 28 maps matched. The candidate build verified the 32 fine
patches and agreed with the fixture plus offsets at every one of the 151,300 coarse samples. It
moved zero exactly protected samples. The producer retained one review finding in this candidate.
Baking the original spec on accepted content revision `a9244da5002a42fa` failed at the same six
protected river-profile samples in both paths. All six lie in the adopted 1 m patch at zone cell
[627, 113], where their recorded heights differ from the 4 m interpolation by 1–2 cm.
Use the preserved fixture for the historical comparison and the replacement spec for current
replacement-aware review.

Run the focused host checks with
`uv run content/greyhaven/authoring/test_terrain_workflow.py`.

### Why the candidate is on the 4 m lattice

The zone's ground is one 4 m grid, which the physics, both clients and the hosts share. worldgen's
amplification keeps every source sample and adds detail only between samples, so on that grid the
amplified surface is the unmodified one. Its detail, up to about a metre, needs a finer collider
and mesh. Erosion moves the samples themselves, so its valleys are in the game without a format
change. `candidate.json` reports both (`checks.amplifiedOnZoneLattice`). Near water a candidate can
add finer ground (below).

### Fine ground near water

A stream 2–3 m wide cannot have a wet bed and dry banks on a 4 m grid. The terrain therefore takes
**fine patches** (#1625, `sim_foundation::TerrainPatch`). Each patch refines a block of whole 4 m
cells 2× or 4× (2 m or 1 m). Every fine sample holds a height offset over the 4 m ground's
bilinear surface. The offsets are zero on the patch's border, so the fine ground meets the cells
beside it exactly: there is no seam, crack or step. The patches are part of the one terrain, so
the same fine ground serves every reader:

- **Footing.** `Terrain::height_at` and `low_within` (spawns, footing, opening the floor over a
  bed below it).
- **Collision.** Both physics backends lay one fine heightfield per patch and remove the 4 m cells
  it refines.
- **Drawing.** The scenery's near grid carries the patches. Both clients' near tiles, ground
  overlays, skirts and `surface()` draw refined cells at fine resolution. Far tiles stay coarse;
  their skirts reach the deepest cut.
- **Content revision.** The revision hashes the patches; a terrain without them keeps its revision.

A spec names its fine blocks in a `fine` section:

```json
"fine": {
  "subdivision": 4,
  "taperSamples": 2,
  "blocks": [{ "zoneCell": [503, 417], "cells": [5, 5] }]
}
```

The blocks keep worldgen's amplified detail over the candidate's coarse ground. The
amplified subdivision must be a multiple of the fine one. With fine blocks, `candidate.bin` is `MMTC`
version 2: version 1's block and offsets, then the patches. `candidate.json` reports their size
(`checks.fine`), and `--verify` checks that the candidate build's terrain holds each patch as
written (`finePatchesInTheBuild`). The fixture export lists a build's patches in
`layers.finePatches`; an ordinary build has none, so its fixture bytes are unchanged.

A stage that carves at fine resolution, such as #1598's channel stage, uses
`content/greyhaven/authoring/fine_ground.py`. `coarse_surface` gives a block's 4 m ground at its
fine samples. The stage shapes that surface and passes it to `patch_from_surface`, which holds the
border and blends the taper. `uv run content/greyhaven/authoring/fine_ground.py --self-test` checks
the encoding and the border rule.

**Cost.** A fine sample costs 4 bytes in the terrain, again in the drawn grid, and 2 bytes in the
candidate file. Each refined cell draws `subdivision² × 2` triangles instead of 2, only on near
tiles. A body's ground read tests each patch at most twice and reads at most 9 × 9 fine samples
(`fine-ground-reads` in `.performance/contract.json`).

### Conflicts

`candidate.json` lists what a reviewer should look at; none of them stops the bake:

- `siteGroundMoved`: gameplay sites whose ground moves. Sites are protected as `blend`, so a spawn
  stands on the new ground.
- `embankment`: a road, pad or the zone boundary left standing prouder of lowered ground.
- `profileMoved`: a road or river profile point whose ground changed.
- `keptDepressions` and `sourceFindings` come from worldgen: closed hollows that stay, and
  inconsistencies of the accepted ground itself, which generation preserves.

### Region-wide candidates and the channel stage

`terrain-candidates/greyhaven-ground.json` (candidate 1, the heart kept) and
`greyhaven-ground-2.json` (candidate 2, the heart reshaped) cover the whole zone grid (#1598,
Greyhaven overhaul layer 1). Their subject is Farmland and Hamlets, with a margin the grid clips
on every side; the fixture needs an area with an atlas region. `greyhaven-ground-poses.json`
adds close brook, ford, Stillwater and river poses to `scripts/review-poses.json`. Two spec keys
extend the bake:

- `keepAdopted`: erosion fades out over `protectionRamp` samples towards every adopted
  refinement's block and leaves the block itself alone, so the ground the owner already approved
  (Delving Heights) is not eroded again. Its water was exact when it was baked, so the channel
  stage still shapes it.
- `channel`: after erosion, `channel.py` shapes the ground under and beside the zone's own water
  volumes (the fixture's `hydrology.waters`):
  - A channel gets a carved bed, shallow at the edge and deepest on the centre line (`depth`),
    with pools and riffles along it (`riffle`). Only ground within `bedReachAboveM` of the surface
    is bed, so a ravine's walls are not cut back. `shallows` keep named fords on a water's own
    course (the brook's) wadeable.
  - On the 4 m lattice the ground between a bed sample and a bank sample is a straight line. A
    channel narrower than a step is therefore only deepened as far as keeps that line crossing
    the surface near the water's edge (`latticeCapCm` in the report).
  - Banks stand above the surface past the edge (`bank.freeboardM`). A last pass raises the
    samples outside the water, by at most `bank.maxRaiseM`, until the ground just past every
    edge stands `bank.edgeFreeboardM` above the surface. Without it, the drawn water's edge would
    hang in the air beside the ground.
  - A lake named in `lakes` gets a shore shelf, a slope and a deep basin. The stage only deepens
    a lake.
  - What it keeps: samples under a `keep` rule (crossings, fords, roads, pads, the shrine, the
    cave), every sample of the cells under a `keepBoxes` box (the player spawn grid, which content
    validation requires at y 0) and the window's edge. Structures and collision geometry are
    kept by the samples of the 4 m cells their footprints touch, since the ground under a
    footprint depends on all of them (not the coarser `structure`/`mesh` locks, whose boxes grown
    by 4 m cover the whole brook). The ground under them is never raised, and never lowered where
    they stand in the water. The bed may deepen on the waterside samples of a structure beside
    the water, under a footprint over `largeFootprintM2` (a rock mass's box is not its base) and
    under the `spans` (the Outpost bridge, the culvert's top, the sink rock).
    `checks.channel.structuresGroundChanged` lists every structure whose ground still moves by
    5 cm or more. The change ramps out over `rampSamples`.
  - `structures: "regrade"` (candidate 2; owner 2026-12-05: the pass may reshape the whole heart)
    re-grades the ground under structures instead of keeping it. Structures stay where they are
    as objects. Every sample of a footprint's cells stays at or above the structure's lowest
    point, which the fixture now exports as `heights` (so nothing floats), and at most
    `regradeRaiseCm` above its ground (so nothing is buried and doors stay clear). A low prop,
    whose top is at most `lowPropM` over its ground (Stillwater's shore boulders), may sink by
    up to `regradeRaiseLowCm`, unless it is listed in `walkedOn` (the lakeshore dock).
    `noBankRaise` names waters that get no banks raised, such as Stillwater's outlet, whose
    levees would block the Hollow's ridge path.
  - Water volumes that are neither a channel nor a named lake (the marsh pools, the shrine's
    cave) stay as they are.

Erosion still keeps every exactly protected sample. The channel stage is the one stage that moves
water samples the policy keeps exact for erosion: `candidate.json` reports how many
(`checks.exactProtectedMovedByChannel`, with `checks.channel.movedUnderRule`), and `--verify` and
`--check-adopted` accept exactly that many. The conflict `bankShortOfFreeboard` counts banks
that would need more than the largest raise, and `checks.channel.edgePointsBelowSurface` the
points just past an edge still below the surface.

A region-wide refinement overlaps Delving Heights' block. Its record names the ground after
Delving Heights as its base, so the build applies the two in order, and `--check-adopted`
compares each refinement with the ground before it and the ground through it (the fixture
exporter's `before=NAME` and `through=NAME`).

`cargo run --release -p mmorpg-core --example water_survey -- --json OUT.json` measures every water
volume against the ground under it (centre and edge depth, bank height past the edge); in a
candidate build it surveys the candidate.

### Candidate 3: the world on the ground and the waterside stage

`greyhaven-ground-3.json` (#1598, after the owner's decisions on candidate 2; the owner's style
reference is [docs/reviews/greyhaven-ground/brook-style.png](reviews/greyhaven-ground/brook-style.png))
also changes what stands on the ground. Three more spec sections:

- `world`: the brook's level (`brook.surface`), structures moved by collider ID (`moves`, each with
  the dressing placements named in `dressing` that move with it, such as a house's sign) and
  dressing placements taken away (`remove`). The stages shape the ground for the moved
  structures and the new level. The bake writes it to `world.json`.
- `waterside` (`waterside.py`): on the `fine` blocks (`source: "coarse"`), it shapes the channels
  it names at 1 m. A **walled** reach is a narrow channel between dry-stone retaining walls whose
  coping is the path; a **natural** reach is a narrow bed with banks rising out of the water; a
  **perched** reach (a channel at a lake's level over lower ground) is a wet bed between levees
  whose crest stands just above the surface. `masonry` lays the walled reach's walls, steps,
  abutments, fences, house foundations and bed stones from asset-tooling's `greyhaven-masonry`
  kit and cuts the bank under each flight of steps. The coarse samples inside a fine block take
  the shaped ground, so far tiles and coarse readers agree with it. The placements are the
  candidate's `dressing.json`; `collision.py --candidate DIR` writes their `collision.json` from
  the kit's proxies, through the same generator as the committed dressing (#683).
- In `channel`: `skip` hands waters to the waterside stage; `keepBoxes` may be `exact` (only the
  samples inside); `floorBoxes` keep the ground above a level (the rock cover over the shrine's
  cave); a lake with `fill` is filled up to its bowl where it lay deeper, and with
  `rampFromKept: false` falls straight to what it keeps; `overWater` structures (the lakeshore
  dock on its piles) do not hold the floor under them up; `noMargin` structures (walls on a
  plaza's edge) take no footprint margin.

A candidate build reads `world.json`, `dressing.json` and `collision.json` beside its
`candidate.bin` (`mmorpg-core`'s `build.rs`, `greyhaven_vale/candidate.rs`): the brook's level
is a build constant, moved colliders and meshes move, and the dressing is added to both clients'
placements and the zone's generated collision. An ordinary build embeds none of them. A kit that
only a candidate places is marked `"candidate": true` in `placed-kits.json`.

### Candidate 4: a new course for the brook

`greyhaven-ground-4.json` (#1598, the owner's decisions of 2026-12-06) runs the Greyhaven Brook
from west to east through the Outpost. The spec extends the world and waterside sections:

- **The course** (`world.brook.course`): the course's `points`, a `bed` for each (waterline
  half width and centre depth, as `landscape.json`'s `villageBed`) and the stepping stones'
  `ford`.
  - **Readers:** the water volume, the scenery's clearance, both clients' ribbons and the
    stepping stones (`candidate::brook_course`).
  - **The accepted course stays for:** the authored ground's carve, so the candidate's offsets
    are still over the accepted ground, and the old sink's rocks, whose collision stands there.
- **The mill race** (`millRace`): the reach above the mill's wheel, at its own level and on its
  accepted bed (`brook::mill_race`). The brook drops at the wheel: lower water above the mill
  would bare the rim's buried rock across the Wolfrun ford.
- **Other world changes:**
  - `spawns` re-places authored creatures, props and people by ID.
  - `evidence` re-places a quest's evidence spot by name.
  - A move's `dressing` names also move Outpost layout decorations.
  - A moved market house leaves its square where it stood.
- **Waterside:**
  - `dry` fills the old bed inside the palisade to the meadow beside it.
  - `walled.widths` lets the walled reach narrow and widen along a meander.
  - `bedStones` may stand `at` a point of the course.
  - `masonry.sink` frames the course's end with limestone.
  - A ford's core is its bed exactly, which may raise it.
  - Each fence piece collides on its own.
  - Where a channel crosses a fine block's border, the border takes the shaped bed.

### Replacing an adopted refinement: Delving Heights candidate 2

`delving-heights-2.json` (#1394, the owner's decisions of 2026-12-07, Atlas 5.1.i1394-3 and
5.1.i1394-4) re-bakes Delving Heights with a 10 m incision cap, the zone boundary free for height
and erosion, and fine ground where the refinement shows. Its review is
[candidate 2 in the Delving Heights review](reviews/delving-heights-terrain/README.md#candidate-2-2026-12-07).
The owner adopted it as reviewed on 2026-12-07 (Atlas 5.1.i1394-5).

- **`replaces`** names the adopted refinement the candidate takes the place of. The bake exports
  the fixture twice: `fixture/` from the accepted ground, `base/` from the ground before the
  refinements (`geography_fixture.py --unrefined`). worldgen amplifies and erodes `base/`, so
  erosion does not run on eroded ground. The bake refuses when the accepted ground in the window is
  not `base/` plus the replaced refinement and the other adopted refinements' offsets, or the
  refinement's block is not the window. `replaces.otherRefinements` counts the samples each other
  refinement changes in the window (Greyhaven ground 4's banks: 381) and how many of them the
  candidate changes too.
- **`candidate.bin` is over the accepted ground**, like any candidate's, so a candidate build,
  `--verify` and `--adopt` work unchanged. Adopted, it is a refinement stacked after the one it
  replaces and after every other refinement in its window (`delving-heights-2` after
  `delving-heights` and `greyhaven-ground-4`), which keeps what they add; rolling it back returns
  to the first.
- `candidate.json` reports the checks against the accepted ground and, under
  `checks.versusUnrefined`, against the ground before the refinements; `maps-unrefined/` holds the
  maps of the second view. Every bake also writes D8 drainage maps (`drainage-*.png`) and, with
  fine blocks, `fine-blocks.png`.

The `fine` section takes three more keys:

- `select` instead of `blocks` picks the blocks from the candidate's own ground: tiles of
  `tileCells` cells of the subject area where at least `minShare` of the samples are valley floor
  (erosion of `valleyIncisionM` or more) or cliff (slope over `cliffSlope`), merged into rectangles.
  `minShare` rises until there are at most `maxPatches`, since every ground read scans the patches
  (`fine-ground-reads`).
- `surface: "cubic"` lays the blocks on the coarse ground's Catmull-Rom surface, after a Gaussian
  of `smoothSamples` samples, instead of its bilinear one. A channel cut diagonally across the 4 m
  lattice then has curved walls and a floor without the lattice's zigzag. Within a sample of an
  exactly protected one the bilinear surface stays.
- `gain` scales worldgen's amplified detail (1 keeps it as made).

### Isendale's ground (#2088, #2096)

Isendale's first refinement, `isendale-ground` (#2088, Atlas 5.1.i2088), was Greyhaven ground 4's
erosion over the whole grid with the Isen's and the Hagwater's reaches carved. Its landform
(#2096) changed the ground under it everywhere (relief scale, tarn, beck, benches), so it could not
be replaced by stacking: it was rolled back (its entry and files removed) and
`content/isendale/authoring/terrain-candidates/isendale-ground-2.json` baked over the new
unrefined ground (Atlas 5.1.i2096-4). That candidate refines the whole grid (its subject is
Tarnwick, with 4 000 m the grid clips on every side): the same erosion (4 m incision cap, creep
0.5, seed `0x4953454e`), the channel stage over every reach of the Isen, the Hagwater and Tarn
Beck and over Isen Tarn's shore (a shelf, a slope and a bowl 6 m deep), and the waterside stage's
natural reaches on 21 fine blocks at 1 m along Tarn Beck, round the tarn and Tarnwick's bench and
along the Isen's torrent. Roads, fords and the spawn pad are exact in Isendale's policy, so the pad
stays at y = 0 and the roads keep their grade; the forests' trunks and the rock fields' boulders
stand on the refined ground, so they do not hold it. It was adopted on the agent's review; the
maps, frames and what looks wrong are in [docs/reviews/isendale-ground](reviews/isendale-ground/README.md).

Isen Tarn's irregular shore (#2102, Atlas 5.1.i2102-6) changed the design's ground round the tarn
again, so `isendale-ground-2` was rolled back the same way and
`content/isendale/authoring/terrain-candidates/isendale-ground-3.json` baked with its settings over
the new unrefined ground. The tarn's `shore` lives in `design.json`: `region_design.py` shapes the
macro bowl inside it, and `terrain_candidate.py` hands every lake's `shore` to the channel stage
(`channel.py`, `lake_norm`, `shore_shelf`), which lays the shelf, slope and bowl along that shore
instead of the ellipse. The water volume stays the ellipse.

## Candidate builds

`MMORPG_TERRAIN_CANDIDATE=<candidate.bin>` at build time makes any build a candidate build:
`mmorpg-greyhaven`'s build script embeds the file, and the terrain of the zone its
`candidate.json` names (Greyhaven when it names none) adds its offsets
(`terrain_refinement.rs`, `Refinements::apply`). The other zones keep their accepted ground. The zone host, both clients and the browser's WASM then share the
candidate ground as they share the accepted one: colliders, footing, scatter heights and
presentation all follow it. Without the variable the embedded file is empty.

A candidate build is for review only. Its content revision differs from the accepted one, so it
refuses worlds saved by an ordinary build and ordinary builds refuse its saves. Use a separate
target directory, because the variable rebuilds `mmorpg-core`. CI never sets it.

```sh
C=$PWD/artifacts/terrain-candidate/delving-heights
P=content/greyhaven/authoring/terrain-candidates/delving-heights-poses.json

# The candidate build's ground is the fixture's plus the offsets; protected samples did not move.
uv run content/greyhaven/authoring/terrain_candidate.py --verify $C

# The existing rules and traversal on the candidate ground, and the walked route.
MMORPG_TERRAIN_CANDIDATE=$C/candidate.bin CARGO_TARGET_DIR=target/terrain-candidate \
  cargo test -p mmorpg-core -p mmorpg-scenery --locked --no-fail-fast
MMORPG_TERRAIN_CANDIDATE=$C/candidate.bin CARGO_TARGET_DIR=target/terrain-candidate MMORPG_ROUTE_TRAIL=$C/trail.csv \
  cargo test -p mmorpg-core --test world --locked delving_heights

# Matched frames: the same poses on an ordinary and a candidate build, native and browser.
python3 scripts/smoke-native.py --review-shots $C/shots/native-live --review-poses $P
MMORPG_TERRAIN_CANDIDATE=$C/candidate.bin CARGO_TARGET_DIR=target/terrain-candidate \
  python3 scripts/smoke-native.py --review-shots $C/shots/native-candidate --review-poses $P
(cd web && MMORPG_TERRAIN_CANDIDATE=$C/candidate.bin bun run build)
uv run --with playwright scripts/review-shots.py --gpu --poses $P --out $C/shots/browser-candidate
```

Tests that compare against recorded fixtures (traces, scenario outputs, the content revision) fail
in a candidate build by design: the ground differs. Read their failures as the list of what
adoption would re-record, not as defects.

The walked route is `tests/world/delving_heights.rs`: along the Delving Track over the Delving
Run's footbridge, then off the road up the hillside to the Delving Mine's pad and down its eastern
slope, on the zone's own physics. It runs in every ordinary build too.

## Adopted refinements

A candidate the owner approved becomes content (#1395, Atlas 5.1.i1395). Delving Heights is the
first. Greyhaven ground 4 (#1598, the brook from west to east) followed on 2026-12-06, the whole
zone's ground over Delving Heights'. Delving Heights candidate 2 (#1394) followed on 2026-12-07,
stacked after both. Isendale's `isendale-ground` (#2088) was the first of another zone, rolled back by its landform
(#2096) and replaced by `isendale-ground-2`, itself rolled back by the tarn's shore (#2102) and replaced by `isendale-ground-3`, in
`content/isendale/terrain-refinements/`. An adopted refinement is two files in
`content/<zone>/terrain-refinements/`, and a folder when it changes the world on its ground:

- `<name>.bin`: the reviewed `candidate.bin`, byte for byte;
- `<name>.json`: its import record. It holds the file's SHA-256, the block of the zone grid, the
  input commits of this repository and worldgen, the fixture fingerprint, the settings and seeds,
  the protection policy, worldgen's output identity and the bake's checks, and the SHA-256 of
  each world file (`world`);
- `<name>/`: the reviewed candidate's `world.json`, `dressing.json` and `collision.json`, byte for
  byte (Greyhaven ground 4's: the brook's level, course and mill race, the moved houses, well,
  lamp, waystone, shrine pieces and inscription, the re-placed spawns and evidence, the removed
  shrine floor, and the walls, flights, fences and limestone with their collision).

`greyhaven_vale/world_changes.rs` applies the adopted refinements' world files in order, then a
candidate build's: moves add up, a later course, level or re-placement replaces an earlier one,
and removed and added dressing accumulate. Every reader of the candidate's world changes (core
water, colliders, spawns, quests and layout; both clients' dressing, brook and ribbons) reads
them there, so an adopted world change is content like the ground under it.

`greyhaven_vale::terrain()` adds the offsets, and any fine patches, to the authored ground
(`greyhaven_vale/refinement.rs`). The zone's one terrain grid then carries them to the collider,
the hosts, both clients and the content revision. No generator runs in the game.
`greyhaven_vale::unrefined_terrain()` is the ground before the refinements: the handcrafted
source, the reference to compare with and what a rollback returns to.

The record also holds a fingerprint of the ground under the block as it was baked from, and of the
offsets (with a version 2 file's fine patches). Building the terrain panics when either differs, so a later edit of the authored ground
in the block (paint, terrain design, a graded road) fails every test that touches Greyhaven until
the refinement is baked and reviewed again or removed.

```sh
# Import an approved candidate folder (refuses uncommitted inputs or another file than the reviewed one).
uv run content/greyhaven/authoring/terrain_candidate.py --adopt artifacts/terrain-candidate/delving-heights
# Then re-record what depends on the ground, and review the diff.
MMORPG_UPDATE_FIXTURES=1 cargo nextest run --workspace --locked

# Check an adopted refinement against the current content: the file and base ground are the
# recorded ones, the ground is the base plus the offsets, and no sample the current protection
# policy classes exact, nor the block's edge, moves.
uv run content/greyhaven/authoring/terrain_candidate.py --check-adopted delving-heights
```

Run `--check-adopted` after adding protected geometry (a road, a structure, water) inside an
adopted block: such an edit need not change the ground, so only this check sees it.

**Rebuild.** Check out the record's `input.mmorpgCommit` and worldgen's `input.worldgenCommit`,
bake with the command at the top and compare `candidate.bin`'s SHA-256 with the record's.

**Roll back.** Remove the refinement's entry from its zone's list (`ADOPTED` in `greyhaven_vale/refinement.rs`, `REFINEMENTS` in `isendale.rs`) and its files,
then re-record the fixtures. The ground is the authored one again. A persistent world saved on the
refined ground belongs to that content revision ([ADR 0015](adr/0015-persistent-world-upgrades.md)).

**Cost.** The grid keeps its size, so collider, mesh, memory and startup are those of the
authored ground. Each build that links the content grows by the file (302,616 bytes for Delving
Heights, 1,432,955 for Greyhaven ground 4 and 830,948 for Delving Heights candidate 2 with their
fine patches, uncompressed). Fine patches add to the zone's memory: candidate 2's 30 about 22 MB
resident with physics.
