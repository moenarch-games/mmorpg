# Terrain candidates for review

An offline terrain candidate is a refinement of one named area's ground that the shared
`worldgen` generator bakes from the [geography fixture](GENERATION_FIXTURE.md) (#1394, campaign
#1392, Atlas 5.1.i1393). It is made for the owner to review: adopt it, adjust its settings or
masks, or reject it. Nothing here adopts one. A candidate changes no file under `content/`, and an
ordinary build has the accepted ground and content revision.

The first candidate is Delving Heights; its review is in
[docs/reviews/delving-heights-terrain](reviews/delving-heights-terrain/README.md).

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

### Why the candidate is on the 4 m lattice

The zone's ground is one 4 m grid, which the physics, both clients and the hosts share. worldgen's
amplification keeps every source sample and adds detail only between samples, so on that grid the
amplified surface is the unmodified one. Its detail, up to about a metre, needs a finer collider
and mesh. Erosion moves the samples themselves, so its valleys are in the game without a format
change. `candidate.json` reports both (`checks.amplifiedOnZoneLattice`).

### Conflicts

`candidate.json` lists what a reviewer should look at; none of them stops the bake:

- `siteGroundMoved`: gameplay sites whose ground moves. Sites are protected as `blend`, so a spawn
  stands on the new ground.
- `embankment`: a road, pad or the zone boundary left standing prouder of lowered ground.
- `profileMoved`: a road or river profile point whose ground changed.
- `keptDepressions` and `sourceFindings` come from worldgen: closed hollows that stay, and
  inconsistencies of the accepted ground itself, which generation preserves.

## Candidate builds

`MMORPG_TERRAIN_CANDIDATE=<candidate.bin>` at build time makes any build a candidate build:
`mmorpg-core`'s build script embeds the file, and `greyhaven_vale::terrain()` adds its offsets
(`greyhaven_vale/candidate.rs`). The zone host, both clients and the browser's WASM then share the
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

## Adoption

Adoption is #1395: a reviewed candidate becomes versioned content through the existing terrain and
content-revision boundary. The candidate file and the build variable are review plumbing and are
not that boundary.
