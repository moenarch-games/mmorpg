# Greyhaven client presentation workloads

Issue #645 extends the zone's operation scaling contracts ([interest](INTEREST_WORKLOADS.md#operation-scaling-contracts-138), [combat](COMBAT_WORKLOADS.md)) to the clients' presentation. It counts work at the boundaries both clients already drive, without a GPU, a browser or a clock: the static scenery's residency streams (`mmorpg_presentation::tiles::Streamer` over the terrain tiles and the static groups, as `mmorpg-wasm`'s `TerrainStream` and `GroupStream` run them for the browser and the native client runs them for its terrain) and the shared `units::UnitPresenter`. Every scenario draws the complete scene with every kit drawn; nothing is hidden to make a count smaller.

```sh
cargo test -p mmorpg-presentation --test presentation_work --locked                      # blocking sentinel
cargo run --release -p mmorpg-presentation --example presentation_work --locked -- --report  # advisory counts
coding-tooling performance work --root .                                                  # declared bounds (performance:work)
```

The December 3 measurements record paired 1080p browser captures, serial native frames, cold and warmed picker entries, and the existing runtime and work checks. The report lists the measured compositor path and the limits of the hardware, combat, and crowd coverage. [December hardware-tier rebenchmark (#1469)](reviews/hardware-tiers/README.md#december-rebenchmark-1469).

## Work dimensions

| Dimension | Greyhaven value | Where it is counted |
| --- | --- | --- |
| Authored static scenery N | static groups, their draws and the terrain tiles: the `scene` line of `presentation_work --report` (above) | `StaticScene` |
| Visible/loaded tiles V | near tiles resident around the camera | `tiles::Streamer::resident_count` |
| Animated characters A | presented units | `UnitFrame::units` |
| Changed presentation entities Δ | units whose projection moved this frame | the scenario's moving wolves |
| Draws per frame | static draw records selected (shown groups, near tiles, far cover) and unit draws, before renderer batching | `Statics::frame`, `UnitFrame::draws` |
| Uploaded geometry and bytes | near tiles and groups built, at the browser's packed layout (64 bytes a vertex, 4 an index); unit geometries first drawn (new resource keys) | build callbacks, `Draw::resource_key` |

## Scenarios

`tests/support/presentation_work.rs` runs them; the example prints one `mmorpg.presentation-work/v1` line each. Camera scenarios settle residency at the hub first (and run one orbit lap of 64 frames); unit scenarios run one warm-up frame and then 64 frames.

| Scenario | Builds (groups + tiles) | Evictions | Uploaded bytes | Largest frame draws | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| stationary frame | 0 | 0 | 0 | 15,724 | 16 near tiles resident |
| camera-only orbit (6 m) | 0 | 0 | 0 | 15,765 | 17 near tiles resident |
| region walk, 512 m east | 233 + 20 | 594 | 7,282,720 | 15,814 | at most 2 builds a frame (budget 10) |

| Scenario | Units | Unit draws | Distinct geometries | Geometry uploads |
| --- | ---: | ---: | ---: | ---: |
| one moving character | 26 | 79 | 10 | 0 |
| dense crowd, 64 wolves (8 moving) | 89 | 268 | 10 | 0 |

Units include the viewer and the NPCs and creatures its projection already shows. The workload registers the Ranger and wolf models. Unit draws count shared primitive draws and imported figure requests. Wolves share one model and upload no procedural body geometry.

## Contracts

`.performance/contract.json` declares the presentation operations beside the zone's; `scripts/operation-work.py` merges the `presentation_work`, `projection_ingest`, `unit_layout` and `seeded_content` examples' samples, the native client's `crowd_frame_work` example's and the browser operations' samples (below) into the same evidence (`unit-frame` combines `presentation_work`'s and `unit_layout`'s metrics by equal dimensions):

| Operation | Dimensions | Bound |
| --- | --- | --- |
| `camera-only-frames` | measured frames, orbit radius | no static builds, evictions or uploaded bytes; largest frame draws constant in frames |
| `region-walk` | metres walked | at most `BUILDS_PER_FRAME + GROUP_BUILDS_PER_FRAME` (10) builds a frame |
| `unit-frame` | animated characters | unit draws linear; no geometry uploads after warm-up; browser layout entity lookups and bytes linear; no warm-frame layout allocations |
| `native-crowd-frame` | players standing in the native crowd view | one skeleton walk per joint palette, none beyond (items, plates, labels and hands read the figure's one pose); at most 160 palette matrices a figure; palettes, skinned draws, palette matrices and warm-frame allocations linear ([Native crowd frame](#native-crowd-frame-1421)) |
| `client-interpolate` | projected units (viewer included) | entity records visited by one frame's interpolation linear; warm-frame allocations none |
| `projection-ingest` | projections ingested (local and online) | at most 1 decode a projection; no unchanged sheet views; no bytes beyond the network payload; sheet views constant |
| `world-frame` | warm frames | at most 8 presenter stage calls a frame; no panel redraws or render-root list rebuilds while nothing changed; one action-bar decode per projection |
| `scenery-frame` | warm frames | no instance-batch view built: each resident instance batch keeps one shown and one hidden renderer batch |
| `ambient-clips` | clips placed, visible near, visible middle | clips sampled in a warm frame constant in placed clips and linear in visible near ones (at most 8 at 4 near and 12 middle) |
| `scene-matrix-frame` | animals placed, animals posed a frame | one walk of the scene's world matrices a frame; animal subtrees recomputed and skeleton updates linear in posed animals, constant in placed ones; one skeleton per animal |
| `unit-held-items` | items a figure carries, items shown a frame | item nodes a warm frame's matrix walk recomputes linear in the shown items, constant in the carried ones; none below a hidden holder (#1113) |
| `unit-pose-frame` | imported units asking the same pose, units changing theirs | no name lookups or matrix allocations in a warm frame; clip mixer updates linear in the changing units, none for a still one (#1089) |
| `kit-rest-frames` | levels of a placed kit entry | no visible empty instanced level in a frame at rest after the kit's arrival frame; drawn meshes constant in levels (#1113) |
| `projection-rules` | projections ingested | no client rule deserialises an ingested projection's page view |
| `page-frame` | units a projection carries | JS objects one tick's page view materialises constant (at most 20); packed unit bytes linear |
| `sun-shadow-casters` | frames of a camera walk | at most 2 sun cascades redrawn a frame; a unit's shadow proxy at most 33 % of its triangles near and 12 % further out; the placed kits keep off-screen shadow casters (#1038) for at most 20 % more placements |
| `seeded-content-entry` | content seeds a fresh page applies | no seeded base part (terrain heights, colliders, solid dressing) and no seeded compiled definition (base, Vale) built again on the way to entry |
| `static-scene-batching` | Greyhaven props the static scene is batched over | one name formatted per batch, not per piece, and no instance geometry compared and found unequal: a piece's geometry is found among those sharing its fingerprint (#855) |
| `scenery-decode` | near terrain samples | no JS object or string and no copied sample per terrain sample: the decoded grids are the `SceneryExport` typed arrays; at most 7 handle reads, decoded objects constant in samples (#1085) |
| `hud-texts` | frames showing each projection | at most 1 `hudTexts` call into WASM a projection, shared by the combat and class HUDs, constant in frames (#1278) |
| `panel-views` | frames showing each projection | at most 1 `panelViews` call into WASM a projection, shared by the minimap, unit frames, waystone panel and depths loot window, constant in frames (#1280) |
| `ambient-skin-draws` | materials of one animal's skin | one skinned mesh, one shared material and one skeleton an animal, constant in materials (#1420) |
| `grass-field-stream` | metres an eye runs east from the hub | the grass field's tiles (#1760, `grass::FieldStream`, both clients): every one of Greyhaven's 660 tiles measured a frame, at most one tile (16,641 lattice samples) built a frame once the first frame built every tile within reach, at most 25 resident |
| `grass-field-frame` | tiles the WebGL 2 field holds | three-lighting's `GrassField` (#1760): the squares a frame culls into view bounded by the view's distance, constant in tiles; a resting eye adds and drops no tile |

The camera-only, projection-ingest and browser unit layout bounds are blocking, through the `presentation_work` and `mmorpg-wasm` `projection_ingest` and `unit_layout` tests that `cargo test` runs: an incremental-update regression that rebuilds, re-uploads or re-evicts static scenery on a camera-only frame (or never settles) fails the first, a second decode, a re-sent unchanged sheet or an extra byte copy fails the second, and a lookup per pair of units, faster-growing layout bytes or a per-character allocation fails the third, and a find per interpolated unit or an allocating warm interpolation fails `unit_layout`'s interpolation test; a seeded page that builds a terrain, collider or dressing part or a compiled definition again fails `mmorpg-wasm`'s `seeded_content` test. Legitimate streaming, LOD and visibility changes stay allowed and the other counts are advisory. The `world-frame` bounds are blocking through `web/tests/frame-stages.test.ts` (`bun test`), which runs the staged frame's stage runner, panel gate, root registry and action-bar cache, the `scenery-frame` bound through `web/tests/scene-building.test.ts` over the real static scene, the `ambient-clips` bound through `web/tests/clip-detail.test.ts`, the `scene-matrix-frame` bounds through `web/tests/held-matrices.test.ts`, the `unit-held-items` bounds through `web/tests/unit-held-items.test.ts`, the `unit-pose-frame` bounds through `web/tests/unit-pose.test.ts`, the `kit-rest-frames` bounds through `web/tests/instanced-levels.test.ts`, the `projection-rules` bound through `web/tests/projection-rules.test.ts`, the `page-frame` bound through `web/tests/page-frame.test.ts`, the `sun-shadow-casters` bounds through `web/tests/shadow-lod.test.ts`, the `hud-texts` bound through `web/tests/hud-texts.test.ts`, the `panel-views` bound through `web/tests/panel-views.test.ts`, the `ambient-skin-draws` bounds through `web/tests/skin-materials.test.ts`, the `grass-field-frame` bounds through `web/tests/grass-field.test.ts` and the `scenery-decode` bounds through `web/tests/scenery.test.ts`. Frame pacing on real hardware stays with the existing wall-clock profilers, `scripts/profile-browser.py` (#546) and the native `outpost_frame_time` (#692); they never gate correctness. `scripts/profile-browser.py --budgets` checks its frame times against runtime budgets (see [Browser runtime budgets](#browser-runtime-budgets-1256)).

### Browser evidence (#1120)

Every declared operation emits evidence: `coding-tooling performance work` reports the whole contract unavailable when one operation, scale point or metric has no sample. A browser operation's measurement lives once, in a helper under `web/tests/support/work/` that runs the real browser code and returns counters. Its bun test asserts the bounds through that helper, and `web/scripts/work-evidence.ts` calls the same helper at every scale point the contract declares and writes the samples, which `scripts/operation-work.py` merges with the Rust examples'. A new browser operation adds its helper, calls it from its test and adds its id and metrics to `MEASUREMENTS` in `web/scripts/work-evidence.ts`. The entry point builds the release `mmorpg-wasm` module first (as the test preload does), so it needs `bun install` in `web/` and the fetched asset bundles.

The whole check, `coding-tooling performance work --root .`, runs on every PR and merge-queue run that changes Rust or browser code, and under full validation (the `work-contract` job of `.github/workflows/validate.yml`, through `scripts/ci-work-contract.sh`; owner decision #1256, Atlas 7.1.i1256); it fails on an invalid contract, missing evidence or a crossed bound. Documentation-only changes leave it out.

### Browser runtime budgets (#1256)

The `browser` section of `.performance/runtime.json` budgets `scripts/profile-browser.py`'s Greyhaven scenarios (`idle`, `move-rotate`, `dense-hub`, `overview`): a floor on fps (frames over their own `requestAnimationFrame` span, #1422: dividing by the requested seconds overstated it up to 3× when a recording ran long) and ceilings on CPU frame and phase milliseconds and on the JS↔WASM boundary crossings a frame. Under `?profile` the page instantiates `mmorpg-wasm` with counted exports and imports (`countWasmBoundary` in `web/src/world/frame-profile.ts`), so each frame reports its export calls, the module's calls into JS imports (each a JS value built or read for Rust: materialization), and the bytes the bindings copied in (`__wbindgen_malloc`) and out (`__wbindgen_free`); the report's `wasmBoundaryPerFrame` holds their distributions and `wasmBoundary.topExports` the most called exports. A crossed ceiling exits non-zero; a metric worse than `.performance/browser-baseline.json` by the section's `warnRatio` prints a warning. Hosted runners have no GPU, so this runs on a GPU machine:

```sh
(cd web && bun run build)
uv run --with playwright python scripts/profile-browser.py --no-sweep --budgets .performance/runtime.json --baseline .performance/browser-baseline.json
```

`--write-baseline .performance/browser-baseline.json` records new values; a change that moves frame times or crossings on purpose (such as the #1257 frame-rate fix) updates the baseline and tightens the ceilings in the same PR.

The native budgets' same-runner rule (Atlas 7.1.i1686: a crossed ceiling main shares on the same runner only warns) does not apply here: the committed baseline is not measured in the same run, so it cannot tell machine load from the change, and a crossed browser ceiling stays an error. On a breach, profile main's build on the same machine by hand to compare.

Hardware tiers (#1381): [docs/reviews/hardware-tiers](reviews/hardware-tiers/README.md) benchmarks the browser and the native client at 1280×720 and 1920×1080 against the provisional tier targets (`--size`, `--combat`, the report's `memory` section and its `fps`, the frame rate over the frames' own span since #1422; natively `MMORPG_PROFILE_SIZE`), and records what limits each and which tiers are unmeasured.

## Projection ingest (#1009)

Each session owns one `mmorpg-wasm` `ProjectionStore`. A projection is decoded once, into the store: the local host's is encoded and decoded inside WASM, so its bytes never reach the page, and an online one crosses once, as the network payload. The page gets a view whose bag (inventory, equipment, stats) and quest sheets are null unless they changed since the previous view; `replication.ts` keeps the earlier copy. The unit presenter and its sound cues read the decoded projection from the store by id; it retains two seconds of projections.

```sh
cargo test -p mmorpg-wasm --test projection_ingest --locked                 # blocking sentinel
cargo run --release -p mmorpg-wasm --example projection_ingest --locked      # samples for the contract
```

| Ticks per path | Decodes per projection | Unchanged sheet views | Extra boundary bytes | Sheet views |
| ---: | ---: | ---: | ---: | ---: |
| 16, 32, 64 | 1 | 0 | 0 | 4 |

Before #1009 each projection was decoded twice (into a complete page object, then again by the presenter), both sheets were materialised for the page every tick, and its bytes crossed the boundary once more for the presenter (and twice for a local projection).

## Browser page frame (#1084)

The page's view of an ingested projection (`wire::ProjectionPage`, `ProjectionView` in `web/src/replication.ts`) carries only what the page reads itself: the viewer's own state, its sheets, doors, raid and party, and the `feedback` events its panels answer (errors and quest progress). Its units cross beside it as one `Int32Array` of 15-word records (`crates/mmorpg-wasm/src/page_frame.rs`), which every page reader indexes through `UnitRecords` (`web/src/unit-records.ts`); `record(index)` builds one whole unit for a rare read. Projectiles, debris, traps, chat and the other events stay in the session's store, where the presenters and client rules read them; the client rules find a view's decoded projection by its `frame` id. The presenter's sound cues cross as a number stream, their kind and key strings only when a cue plays.

| Units in a projection | JS objects a tick's view materialises | Packed unit bytes | Complete projection object (before #1084) |
| ---: | ---: | ---: | ---: |
| 4 | 17 | 240 | 44 |
| 8 | 17 | 480 | 60 |
| 16 | 17 | 960 | 92 |
| 28 | 17 | 1 680 | 140 |

Before #1084 every ingest built the complete projection as JS objects through `serde-wasm-bindgen` (each unit an object with position, velocity and flag objects beside it, every event, chat line, projectile and piece of debris), and the sound cues crossed as a JSON string the page parsed every frame. One projection's byte budget holds about 30 such units, so the scale stops at 28.

## Browser unit layout (#1057)

`mmorpg-wasm`'s `Units` lays each unit frame out as typed-array records in WASM memory (`crates/mmorpg-wasm/src/unit_layout.rs`): `u32` words, `f64` numbers and the draws' `f32` model matrices, which `web/src/world/unit-presenter.ts` reads through views it rebuilds only when memory grows or a buffer moves. Draw ids, resource keys, clip names and every other string cross once, when first interned; the page keeps its renderer nodes by draw id and updates them in place, without parsing, matrix copies or new node objects. Each push indexes the projection's records by entity, so sampling is one lookup a unit. Imported model requests stay fresh objects each frame, because the model kit keeps their tint and layers by reference.

```sh
cargo test -p mmorpg-wasm --test unit_layout --locked                 # blocking sentinel
cargo run --release -p mmorpg-wasm --example unit_layout --locked      # samples for the contract
```

| Characters | Entity lookups | Layout bytes | Warm-frame allocations |
| ---: | ---: | ---: | ---: |
| 8 | 42 | 12 672 | 0 |
| 16 | 58 | 16 096 | 0 |
| 32 | 90 | 22 944 | 0 |
| 64 | 154 | 36 640 | 0 |

The allocator counts the adapter's own sampling and layout, not the shared presenter's frame, whose draws still own their strings. A warm frame allocates nothing in the adapter with the wolf model loaded. Before #1057 the frame crossed as one JSON string, every sampled and imported unit searched the projection's records linearly, and the page parsed it and copied every matrix into a new node.

## Snapshot interpolation (#1058)

Both clients draw units with `mmorpg-client-model`'s `SnapshotHistory`, 2 ticks behind the newest projection (Atlas 6.1.i1058). Each push sorts the projection's record indices by entity once (into a buffer reused from a dropped projection), so a frame's sample walks the two bracketing projections side by side: it visits each of their records once, and it writes the poses into a buffer the caller keeps. The browser's `Units` samples it inside WASM from the projections it was pushed; the page only sends how far the frame lags the newest projection and, while it predicts, its own body. `unit_layout`'s `interpolation` workload measures that adapter step at 9 to 64 projected units:

| Projected units | Records visited a frame | Warm-frame allocations |
| ---: | ---: | ---: |
| 9, 17, 33, 64 | 2 × units | 0 |

Before #1058 the native client found each unit's next record with a linear search (quadratic in projected units) and the browser built a map and new unit objects every frame in TypeScript, then sent the sampled units back across the boundary.

## Native crowd frame (#1421)

The #1381 benchmark found the native crowd (`outpost_frame_time`'s `crowd` view) costing far more CPU than GPU. Two costs grew with the figures:

- **Posing.** A figure's body was posed for its palette, then posed again from its local transforms for every held item, plate, hair, beard and headwear socket, its head label and its channel hand: 336 skeleton walks for 113 palettes at 64 players. `Model::frame_pose` now poses it once, and everything on the figure reads that pose (`extra_skeleton_walks`: 0).
- **Palettes.** asset-tooling's bodies are gltfpack-quantized: each mesh node dequantizes through a uniform scale and offset that its skin carries in every inverse bind matrix, so each mesh added a copy of the 65-joint rig to the figure's palette (845 slots, a 54 KB upload per figure and frame). The scale and offset is now folded into the mesh's bind-pose vertices at load (`BindShape`), and its joints share the palette's slots wherever their inverse binds then agree: 65 slots for one body base, 123 to 133 where one mesh is bound in another pose. The skinned result is the same to within float rounding; the baseline and the change differ in under 0.5 % of the crowd shot's pixels, at silhouette edges.

`crowd_frame_work` (`native-crowd-frame` in the contract) counts one warm `Presentation::frame`; the hub's residents fill the projection up to 64 units, so 8 players already show 76 palettes:

| Players | Skeleton walks (before) | Palette matrices (before) | Largest palette (before) | Warm-frame allocations (before) |
| ---: | ---: | ---: | ---: | ---: |
| 8 | 76 (206) | 4,038 (16,717) | 133 (845) | 5,102 (6,021) |
| 16 | 84 (239) | 4,848 (23,477) | 133 (845) | 6,153 (7,303) |
| 32 | 100 (302) | 6,294 (36,997) | 133 (845) | 8,174 (9,777) |
| 64 | 113 (336) | 7,435 (52,292) | 131 (845) | 9,730 (11,753) |

#1090 gives each skinned draw a numeric figure and part key and reuses the baked mesh's key. Native and WebGPU use those same identities. The warm allocation counts at 8, 16, 32 and 64 players are 1,698, 3,128, 3,715 and 3,861. The figures still use one skeleton walk per palette.

Frame time at 1920×1080 on the RTX 3060 Ti during #1421 (`MMORPG_PROFILE_CROWD`, medians of three or four alternating runs started with the load under 3 and the GPU idle, advisory):

| Players | Frame p50 / p95 / p99 ms | `Presentation::frame` | Draw resolution | `prepare` | GPU |
| --- | --- | ---: | ---: | ---: | ---: |
| 16, before | 11.6 / 13.1 / 15.0 | 2.74 | 0.79 | 1.33 | 4.16 |
| 16, after | 9.0 / 10.0 / 12.1 | 1.46 | 0.60 | 1.10 | 3.79 |
| 64, before | 15.2 / 18.1 / 20.1 | 4.33 | 1.13 | 1.89 | 5.13 |
| 64, after | 10.5 / 11.6 / 14.0 | 2.00 | 0.68 | 1.34 | 4.46 |

The upload `prepare` reports fell from 3.6 MB to 0.7 MB a frame at 64 players. Under contention from another process on the GPU the same baseline measured 21 to 22 ms at 64 players, close to #1381's 23 ms.

## Browser draw calls at the fixed profile locations (#683)

#683 (world art separated from collision) was measured with `scripts/profile-browser.py` at its fixed locations. **Before** is `1593c054`, the parent of #683's first slice (#764). **After** is `b39cbca3` (main, 2026-11-24). Both builds ran with the current script on Chromium 159, headless, ANGLE Vulkan, on an RTX 3060 Ti at 1440×900 and pixel ratio 1:

```sh
python3 scripts/profile-browser.py --no-sweep --out report.json   # ANGLE Vulkan, the script's default since 2026-11-27
```

Two runs were made of each build, and the table shows their mean. For rAF p95, it shows the worse run. One "after" run hid `EXT_disjoint_timer_query_webgl2`, because the "before" page has no timer queries. The rAF interval is frame pacing. The main-thread frame is the page's `?profile` CPU time. GPU time per pass (#1106) exists only in the "after" build. The "before" build used today's rolling asset bundles, and its Ranger figure was copied from "after", because that commit's Ranger fetch no longer resolves.

| Location | WebGL draws | three.js calls | Triangles (M) | rAF p50 / p95 ms | Main-thread frame p50 / p95 ms | GPU p50 / p95 ms (after) |
|---|---|---|---|---|---|---|
| `idle` | 11.8k → 32.9k | 1297 → 627 | 8.4 → 9.0 | 16.7 / 16.8 → 16.7 / 33.4 | 10.4 / 13.8 → 21.5 / 26.6 | 17.3 / 19.5 |
| `move-rotate` | 9.7k → 32.2k | 1296 → 564 | 6.8 → 8.6 | 16.7 / 16.8 → 16.7 / 33.4 | 11.3 / 15.3 → 20.1 / 30.5 | 14.4 / 20.9 |
| `dense-woods` | 9.6k → 25.2k | 713 → 381 | 9.9 → 8.1 | 16.7 / 16.8 → 16.7 / 33.3 | 8.8 / 11.6 → 14.9 / 19.1 | 15.7 / 17.8 |
| `dense-hub` | 10.5k → 23.7k | 1132 → 443 | 10.7 → 7.4 | 16.7 / 16.8 → 16.7 / 16.8 | 10.1 / 13.3 → 14.6 / 19.3 | 14.8 / 16.7 |
| `western-lake` | 6.9k → 18.6k | 621 → 285 | 5.5 → 4.7 | 16.7 / 16.8 → 16.7 / 33.3 | 8.3 / 11.8 → 11.6 / 16.8 | 16.2 / 17.2 |
| `overview` | 9.9k → 27.7k | 900 → 529 | 7.4 → 7.7 | 16.7 / 16.8 → 16.7 / 16.8 | 9.2 / 13.3 → 14.2 / 16.9 | 14.7 / 16.4 |

**Result:** the 60 FPS median holds at every location, but "after" doesn't hold 60 FPS at all of them:
- At `idle` and `move-rotate`, at least 5 % of frames miss a vsync (rAF p95 33 ms). The main-thread frame median is above 16.7 ms at both, and GPU time is near or above it.
- `dense-woods` and `western-lake` miss in at least one run.
- `dense-hub` and `overview` hold 60 FPS.

"Before" held 16.8 ms p95 everywhere.

**Where the draws come from:** three.js-level calls about halved, mostly because the shadow passes fell from about 990 to 150 calls at `idle`. The rise in WebGL draws is all `WEBGL_multi_draw` sub-draws of the static-scenery `BatchedMesh`es (`web/src/world/static-batches.ts`), which draw every instance in every view. They went from about 6.6k to 21.9k per frame, and the count is the same at every location. The two largest batches have about 2.9k and 2.75k sub-draws, each drawn twice a frame. Over the same span, the main-thread `render` phase at `idle` went from 5.4 to 15.3 ms p50. Its top self time is three's `updateMatrixWorld`, `multiplyMatrices` and `traverse` (about 16 %). The range has 220 commits, 10 of them #683's, and this measurement doesn't attribute the change to individual commits.

**Cell culling (#1113, 2026-11-26):** `StaticBatches` (kit modules, walk-in buildings) now culls by 64 m ground cell. A drawn batch stays one per material and hides the instances of the cells outside the main view, rebuilding its draw list only in a frame a cell enters or leaves it and testing nothing while the view stands still (`CellCulledBatch`); shadow batches split per cell, so a sun cascade skips the cells outside it. Splitting the drawn batches per cell as well was tried and rejected: it cut the same draws but added 120–250 main-pass calls at `idle`, about 2 ms more issue time. `static-batch-views` in `.performance/contract.json` bounds a view's work. Measured with `scripts/profile-browser.py`'s scenarios on Vulkan ANGLE (RTX 3060 Ti, 1440×900, load average 2–3), baseline and change interleaved, two runs each (p50s):

| Location | WebGL draws / frame | FPS | Main-thread frame (ms) | GPU (ms) | main-opaque calls |
| --- | --- | --- | --- | --- | --- |
| `idle` | 29.6–30.8k → 16.9k | 27.5–27.8 → 28.7–28.8 | 23.6–24.4 → 20.4–21.3 | 16.0–17.0 → 15.5–15.7 | 442 → 442–445 |
| `dense-woods` | 22.5–22.7k → 7.2k | 35.3–36.3 → 39.0–40.0 | 17.8–18.1 → 17.7–18.2 | 18.9–20.1 → 17.1–17.6 | 179 → 151 |
| `dense-hub` | 24.1–24.3k → 9.3–9.4k | 35.8–36.3 → 39.5–39.8 | 18.9–19.0 → 18.2–18.3 | 17.6–17.9 → 16.0 | 341 → 333 |
| `western-lake` | 22.2k → 5.7k | 36.0–36.7 → 37.0–38.7 | 15.5–15.7 → 16.1–17.0 | 17.5–17.8 → 15.5–15.9 | 125 → 81 |
| `overview` | 24.2–25.3k → 7.7k | 35.2–36.7 → 36.2–37.8 | 19.4–20.4 → 20.5–21.6 | 17.5–18.7 → 17.0–17.7 | 506 → 506 |

The sub-draws were cheaper than their count suggested: removing two thirds of them saves 1–2.5 ms of GPU time and a few FPS, not a whole vsync. The frame stays bound by the main thread issuing three.js calls and three-lighting's per-frame setup between passes (about 4 ms at `idle`, render-engine's `#renderPasses` scene walk).

## Per-frame matrices and projection reads (#1257)

The browser's frame rate had fallen from about 61 to 39 fps at `idle` between 2026-11-07 and -27. A V8 profile of a readable (unminified) build attributed the main-thread cost the page itself controls:

- **Two walks of the scene's world matrices a frame.** `onceAcrossPasses` (`web/src/world/lighting.ts`) brings them up to date for all passes, and render-engine's own frame asked the scene again; the second walk is skipped (`scene-matrix-frame`).
- **Ambient animals' bones.** Every animal's skeleton (about 1,900 nodes, most hidden or holding a pose) was recomposed every frame, and each of an animal's two to eight skinned meshes carried its own copy of the same skeleton, so its bone matrices were recomputed and its bone texture uploaded once per mesh. Each animal now shares one skeleton per skin, and `HeldMatrices` (`web/src/world/held-matrices.ts`) recomputes its subtree, and its bone texture, only in a frame it moved or sampled its clip. Texture uploads at `idle` fell from about 147 to 38 a frame (`scene-matrix-frame`).
- **Projection views deserialised again.** A dozen client rules (action bar, chat log, combat text, quest views, ...) took the page's projection view and deserialised the whole projection through `serde-wasm-bindgen`, about 32,500 calls into the page a frame. `ProjectionStore` now remembers each view it hands out with its decoded projection, which the rules read: 2,700 import calls and 510 export calls a frame remain (`projection-rules`).
- Grass cells no longer recompose their identity matrices, and the sword arm fit skips its three rig lookups in frames without a sword clip.

Imported unit models were left alone: their unmerged skins bind the same joints with different inverse bind matrices, so they cannot share a skeleton. What remains of the render phase is three's per-draw issue and render-engine's whole-scene walks per pass (material assignment, caster lists, one `projectObject` walk per cascade and two for the main pass).

Measured with `scripts/profile-browser.py --no-sweep` (Chromium, ANGLE Vulkan, RTX 3060 Ti, 1440×900, pixel ratio 1), minified builds of `17682571` (before) and this change (after), interleaved, two runs each, mean of the p50s:

| Location | FPS | Main-thread frame (ms) | `render` phase (ms) | GPU (ms) |
| --- | --- | --- | --- | --- |
| `idle` | 37.2 → 41.6 | 22.6 → 20.4 | 16.2 → 15.0 | 16.8 → 17.4 |
| `move-rotate` | 48.1 → 54.9 | 17.8 → 16.3 | 11.7 → 10.8 | 12.6 → 12.9 |
| `dense-woods` | 42.8 → 44.5 | 13.4 → 13.2 | 9.1 → 8.4 | 16.3 → 16.8 |
| `dense-hub` | 52.0 → 54.5 | 13.9 → 13.3 | 9.3 → 8.9 | 13.3 → 13.8 |
| `western-lake` | 48.0 → 51.1 | 12.6 → 10.9 | 7.8 → 7.3 | 14.4 → 15.4 |
| `overview` | 49.5 → 53.8 | 15.0 → 13.2 | 10.1 → 9.6 | 13.3 → 14.0 |

`idle` still misses 60 fps: its main-thread frame is above 16.7 ms and its GPU time near it.

## Idle and move-rotate main thread (#1113, 2026-11-29)

Since #1222 (cell culling) a frame draws 12–13k WebGL draws at `idle`, not 33k. The main thread still bound `idle` and `move-rotate`. Two changes:

- **three-lighting at render-engine `46db0e9`.** This brings render-engine #178 (the frame's walk skips hidden subtrees), #180 (flat array uniforms, a shadow material per object kind) and #182 (the frame's values in one uniform block).
- **Hidden held items leave the matrix walk.** Every figure carries each chore item, throwable and bolt it may show, hidden on a hand or belt joint (#904). Those joints move every frame, so `onceAcrossPasses`'s one `scene.updateMatrixWorld` recomposed about 2,500 hidden item nodes a frame at the hub (340 holders on 19 residents). That was half of the walk, 1.6 ms p50 and 2.8 ms p95 of the frame measured in place, and 11 % of the main thread in a V8 profile of `idle`. `holdWhileHidden` (`web/src/world/held-matrices.ts`) skips a hidden holder and marks it, so the first walk after it is shown recomputes it before any pass draws it. This cut the walk to 1.0 / 1.8 ms. `unit-held-items` bounds it.

**Measuring frame pacing:** under `--angle vulkan` (the default), headless Chromium composites in software: `chrome://gpu` reads "Compositing: Software only". Each WebGL frame is then read back with a synchronous `GLES2::ReadPixels` and `Finish` inside the compositor commit, 6.6 ms p50 on the page's main thread in a `move-rotate` trace (1,230 waits). That caps rAF there near 30 fps whatever the page does, and a GPU-composited browser never pays it. `--angle gl` (headless, on a machine with a display) reaches the same GPU with hardware compositing, the backend desktop Chromium uses on Linux, so the rAF figures below come from it. `--enable-features=VulkanFromANGLE` gives Vulkan hardware compositing but no WebGL context. The CPU-phase and GPU-pass figures are the page's own and hold under either backend.

`scripts/profile-browser.py --no-sweep --angle gl` (headless Chromium 159, RTX 3060 Ti, 1440×900, pixel ratio 1, load average 2–6, other workers on the machine): main `2dbef8be` three runs, this change two, interleaved. rAF p95 is shown per run, the rest as the mean of the runs' p50s (CPU p95 as its mean):

| Location | rAF p95 ms | CPU frame p50 ms | CPU frame p95 ms | `render` phase ms | GPU ms |
| --- | --- | --- | --- | --- | --- |
| `idle` | 33.4 / 33.4 / 33.3 → 16.8 / 16.8 | 18.6 → 14.3 | 23.9 → 20.4 | 14.6 → 10.5 | 11.4 → 10.5 |
| `move-rotate` | 33.3 / 33.4 / 33.4 → 33.2 / 16.8 | 17.2 → 14.9 | 24.5 → 20.9 | 12.2 → 10.9 | 10.8 → 10.6 |
| `dense-woods` | 16.8 / 33.4 / 16.8 → 16.8 / 16.8 | 10.9 → 9.3 | 14.5 → 12.4 | 7.3 → 5.5 | 13.9 → 13.7 |
| `dense-hub` | 16.7 / 16.8 / 16.7 → 16.7 / 16.7 | 12.4 → 9.0 | 15.3 → 13.6 | 8.6 → 5.7 | 11.0 → 10.6 |
| `western-lake` | 16.8 / 33.3 / 16.8 → 16.7 / 33.3 | 11.1 → 7.6 | 14.8 → 10.3 | 7.2 → 4.1 | 13.4 → 13.4 |
| `overview` | 16.7 / 16.7 / 16.8 → 16.7 / 16.7 | 13.1 → 10.0 | 16.2 → 14.3 | 9.3 → 6.5 | 12.6 → 12.3 |

`idle` holds vsync at p95 in both runs, where main missed it in all three. `move-rotate` held it in one run of two. Its slow frames are spikes in the render phase (p95 16.5 ms against 11 ms p50) while the camera turns. They have not been profiled on their own. A likely cause is that the cell-culled batches change which instances they show (`CellCulledBatch`), and three then rebuilds each changed batch's draw list over all of its instances. What remains of the `idle` frame is three's per-draw issue (about 580 calls), three-lighting's work between passes (2.7 ms issue) and the NPCs' skeletons. The 19 residents carry 125 skeletons (11.7k bones), because their skins bind the same joints with different inverse bind matrices.

### Empty kit levels at rest (#1113, 2026-11-30)

The rest of the `idle` render phase was mostly draws that drew nothing. In one idle frame three's `renderBufferDirect` ran for about 408 objects in each sun cascade and 791 in the main pass, but only 44 and 409 of them issued a draw. The rest were the placed kits' empty levels: `InstancedMeshes` with no instance, visible and in view. Each still cost a program switch, a vertex array setup and its uniforms. `InstancedLevels` draws every level empty on a kit's first selection so that its programs compile when the kit arrives. Its kits call `apply` only when the selection changes, though. With the camera at rest, or a kit with nothing in reach, the empty levels stayed drawn. A frame without a new selection now calls `settle`, which hides them one frame after the arrival frame. The draws and the image are unchanged. `kit-rest-frames` bounds this. Under `?profile`, the profiler also built each draw's labels anew (a walk up the tree, a string and a regular expression per draw), about a tenth of the profiled render phase. It now caches them per object.

**Measuring:** `--angle gl` gets no WebGL context while the machine's screen is locked, and a headed window is then throttled to 1 fps. `--angle gl-egl` (ANGLE on OpenGL ES through EGL) reaches the GPU headless without a display and composites in hardware like `gl`.

`scripts/profile-browser.py --no-sweep --angle gl-egl` (headless Chromium 159, RTX 3060 Ti, 1440×900, pixel ratio 1, load average 1.5–3.6, GPU otherwise idle): main `2273e5b5` and this change, three runs each, interleaved. rAF p95 is shown per run, the rest as the mean of the runs' values:

| Location | rAF p95 ms | CPU frame p50 ms | CPU frame p95 ms | `render` p50 ms | GPU issue p50 ms |
| --- | --- | --- | --- | --- | --- |
| `idle` | 16.8 / 16.8 / 16.8 → 16.7 / 16.8 / 16.8 | 14.3 → 11.5 | 19.5 → 15.5 | 10.4 → 7.6 | 9.4 → 6.5 |
| `move-rotate` | 16.8 / 16.8 / 33.2 → 16.8 / 16.8 / 16.8 | 15.0 → 12.5 | 21.0 → 16.3 | 11.1 → 7.9 | 9.8 → 6.7 |
| `dense-woods` | 16.7 / 16.8 / 16.7 → 16.8 / 16.7 / 16.8 | 7.9 → 7.5 | 11.3 → 10.9 | 4.5 → 4.3 | 3.9 → 3.6 |
| `dense-hub` | 16.8 / 16.8 / 16.7 → 16.7 / 16.8 / 16.8 | 9.9 → 8.4 | 13.8 → 12.0 | 6.0 → 4.8 | 5.2 → 4.1 |
| `western-lake` | 16.7 / 16.7 / 16.7 → 16.8 / 16.7 / 16.7 | 8.1 → 6.7 | 11.7 → 10.5 | 4.4 → 3.5 | 3.6 → 2.9 |
| `overview` | 16.8 / 16.8 / 16.7 → 16.8 / 16.7 / 16.7 | 10.5 → 9.3 | 15.1 → 12.9 | 6.9 → 5.7 | 6.1 → 5.0 |

`idle` and `move-rotate` now hold vsync at p95 in every run, and their CPU frame stays under 16.7 ms at p95. Without `?profile`, a 10 s V8 profile of both views shows what remains of the render phase: the scene-graph walks (`updateMatrixWorld` and three-lighting's pass lists, over about 7,400 nodes, 4,300 of them the 19 residents' rigs), the skeletons' bone updates, and three's per-draw state changes.

## Masked foliage depth pass (#1114, 2026-11-29)

The nature kit's leaf cards (`alphaMode: 'mask'`) were the largest GPU cost of the dense views. The profiler now splits `main-opaque:nature` into its masked leaves (`nature-leaves`), their depth pass (`nature-depth`) and the rest (bark, `nature`). The leaves cost 7.5 of the 8.4 ms in `dense-woods`. Drawn unlit with the same `discard` they cost 0.8 ms, so nearly all of it was lighting (cascaded shadows, environment light, fog) of overdrawn layers: `discard` costs a draw its early depth test, so every overlapping card was lit and then drawn over. Alpha-to-coverage instead of `discard` measured worse (10.4 ms), because it lights the cards' cut-out texels too.

`InstancedLevels` (`web/src/world/instanced-levels.ts`) now draws each masked part's settled instances twice, from the same instance buffer. First a depth pass among the opaque draws: the material's alpha cut-out, no colour, no shadow. Then the lit pass, which three-lighting draws after the opaque draws (Bevy's AlphaMask3d), tests for equal depth and writes none. It lights each visible sample once. Both passes declare `invariant gl_Position`. The output matches main: review shots at the woods and hub viewpoints differ from main by sparse speckles of a few levels in the foliage, close to the run-to-run noise. The lit part keeps the masked shadows. The cross-fading instances stay single-pass.

Interleaved builds of main `e23d75d3` and this change, three rounds each (headless Chromium `--angle gl`, RTX 3060 Ti, 1440×900, pixel ratio 1), p50 GPU ms per frame:

| Location | nature (bark + leaves + depth) | of which leaves | GPU frame |
| --- | --- | --- | --- |
| `dense-woods` | 8.4 → 2.7 | 7.5 → 1.2 (+ 0.6 depth) | 13.9 → 9.6 |
| `dense-hub` | 3.5 → 1.5 | 3.2 → 0.7 (+ 0.4 depth) | 12.3 → 10.5 |

A `--no-sweep` run, compared with an earlier one of main (not interleaved), lowered every view's GPU p50 (`western-lake` 13.5 → 7.7 ms, `overview` 13.0 → 10.3 ms) for 85–280 more draws a frame. The depth passes cost the CPU nothing measurable. Terrain (1.9 ms in `dense-woods`) is now the largest main-pass cost there.

## Fewer three.js draws: animals and grass (#1420, 2026-12-02)

The #1381 benchmark found the main thread, mostly three's render call, keeping the browser under 60 fps. Counted per object with a draw-key probe (three's calls and `WEBGL_multi_draw` entries, every pass), Greyhaven's starting view spent about 170 of its 690 three.js calls a frame on ambient animals and 65 on grass; the overview drew 134 grass meshes and the hub 100. Two changes, both drawing the same pixels:

- **One draw per animal** (`web/src/world/skin-materials.ts`). three's glTF loader makes each primitive of a skinned mesh its own `SkinnedMesh`, so an animal drew once per material (four to eight). Every species' textures are 128 × 128 with one sampler, and its materials differ only in base colour, roughness and texture: they merge once per species into one geometry whose vertices carry the material's colour (times `COLOR_0`), roughness and texture layer, drawn with one `LitMaterial` that samples an array texture at the same UV. Ambient animals and livestock are skinned clones of that template. `ambient-skin-draws` bounds it.
- **Grass by blocks of 2 × 2 cells** (the former `web/src/world/grass.ts`, replaced by three-lighting's `GrassField` in #1760). Each kind of clump of a block is one `InstancedMesh` over its cells' clumps in rank order, so the prefix a frame draws holds every clump any of the cells may show; the vertex stage already decides each clump's dissolve and LOD band, and a clump it would discard whole now leaves the clip volume instead of rasterising. A settled field of 113 resident cells drew 199 grass meshes and then 72.

Matched shots (`scripts/review-poses.json`'s poses, four ambient animals up close and the four debug viewpoints, reduced motion, ANGLE GL ES on the GPU) are identical to main's: at most 3 of 255 on one channel at the animals, and the only larger difference, 0.03 % of the overview's pixels, shows between two captures of main as well.

`scripts/profile-browser.py --no-sweep --combat --angle gl-egl --size 1920x1080` (headless Chromium 159, RTX 3060 Ti, pixel ratio 1), main `2df4b10a` and this change interleaved, three runs each, each started at a load average under 2.5 (one main run rose to 7.6), mean of the runs' values; fps is the frames over their own span (`fpsOverSpan` before #1424, `fps` since):

| Scenario | three.js calls | WebGL draws | `render` p50 / p95 ms | CPU frame p50 / p95 ms | GPU p50 ms | fps |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `idle` | 639 → 484 | 13.4k → 12.5k | 8.0 / 11.4 → 6.8 / 9.8 | 12.2 / 16.4 → 11.5 / 14.9 | 10.5 → 10.1 | 57.0 → 57.8 |
| `move-rotate` | 593 → 450 | 8.5k → 8.0k | 9.1 / 13.2 → 7.3 / 10.8 | 13.8 / 18.2 → 12.4 / 16.1 | 10.7 → 10.1 | 53.2 → 54.8 |
| `dense-woods` | 335 → 332 | 3.6k → 3.8k | 5.3 / 7.5 → 4.3 / 6.7 | 9.2 / 12.1 → 8.4 / 10.9 | 11.2 → 11.0 | 57.2 → 58.1 |
| `dense-hub` | 430 → 428 | 5.4k → 5.8k | 6.3 / 9.2 → 5.3 / 8.5 | 10.2 / 14.2 → 9.4 / 13.2 | 11.0 → 10.8 | 55.7 → 56.2 |
| `western-lake` | 203 → 206 | 2.5k → 2.5k | 3.9 / 6.1 → 3.6 / 5.9 | 7.9 / 11.1 → 7.5 / 10.0 | 9.4 → 9.4 | 55.5 → 55.4 |
| `overview` | 494 → 438 | 5.6k → 5.5k | 7.7 / 10.3 → 5.8 / 9.1 | 11.6 / 15.2 → 9.7 / 14.0 | 12.6 → 12.4 | 56.1 → 56.3 |
| `combat` | 511 → 477 | 4.4k → 4.3k | 6.0 / 9.5 → 4.6 / 7.1 | 10.9 / 16.5 → 8.7 / 12.9 | 11.1 → 10.9 | 54.4 → 56.3 |

The grass follows the character, which these scenarios leave at its spawn, so the debug viewpoints away from it (woods, hub, lake) draw about as many calls as before; main's runs there were noisier (render p50 4.4–6.7 ms in the woods against 4.2–4.3), which the means carry. The frame rate stays under 60: what remains is about 450 three.js calls at `idle`, of which the 9 to 19 NPCs in view draw 6 to 7 each (merged clothing, eyes, eyebrows, arms, body, hair and beard: different KTX2 textures with normal and metallic-roughness maps, each unit with its own materials for its tint), the placed kits' instanced levels 35 to 60 and the nature 26 to 46. Those are the next candidates.

## Greyhaven through render-engine in the browser (#1291)

The spike that measured this was removed afterwards (#2024); commit `07e15932` is the last one with it.

Evidence for Atlas 6.3.5, not an adoption: the path `outpost_frame_time` runs natively (zone simulation, scenery, `WorldScene`, `Presentation`, `SceneRenderer`) compiled to `wasm32-unknown-unknown` and drawn through render-engine on WebGPU (`mmorpg_client::graphics::browser`, exported by `mmorpg-webgpu-spike`, run by `scripts/webgpu-spike.py`). On `wasm32` `mmorpg-client` builds only its presentation and rendering modules; the assets are embedded as natively (a 341 MB module), meshoptimizer's decoders are their Rust port (`meshopt-rs`; its quaternion filter decoded the figures' clips wrongly and is replaced by a port of meshoptimizer's own) and the clock is the page's. There is no input, interface, audio or network.

A browser gives no blocking wait for the GPU, so each view's 240 frames are submitted back to back and awaited in batches of 16. Chromium 159 WebGPU, RTX 3060 Ti, 1280×720, 2026-11-28, main-thread milliseconds per frame (medians; build is `Presentation::frame`, the stages of rendering are `FrameRenderer::render`'s):

| View | Build | Collect | `prepare` | `encode` | Main thread | Wall per frame | Draws (main + shadow) | Triangles (main + shadow) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `starter` | 1.7 | 0.9 | 3.6 | 1.3 | 7.6 | 8.4 | 726 + 2 797 | 1.7 M + 6.3 M |
| `hub` | 1.8 | 0.9 | 3.5 | 1.3 | 7.5 | 8.5 | 497 + 2 960 | 2.4 M + 7.0 M |
| `woods` | 1.7 | 0.9 | 3.5 | 1.0 | 7.2 | 8.1 | 307 + 2 325 | 2.6 M + 6.8 M |
| `vale` | 1.8 | 1.0 | 3.3 | 1.3 | 7.4 | 8.3 | 968 + 2 168 | 2.0 M + 4.7 M |
| `lake` | 1.7 | 0.9 | 3.5 | 0.8 | 6.9 | 7.9 | 169 + 2 077 | 1.2 M + 6.2 M |
| `crowd` (64 players) | 4.9 | 1.6 | 4.8 | 1.6 | 12.9 | 14.2 | 548 + 3 170 | 2.6 M + 12.8 M |

That run used render-engine `353763a` (its #174 halves the calls a draw makes); with the revision this repository locks (`9adf005`) the main thread took 7.5 to 9.6 ms in the five single-player views over two runs. The first frame of the first view takes about 6.6 s (uploads and pipeline creation), the module 0.9 s to compile and the world 6.5 s to build.

Beside it, the three.js client at the same named viewpoints (`scripts/profile-browser.py`, 1440×900, three-lighting at render-engine #181, median of three runs' p50s): the `units`, `scene` and `render` phases together take 14.3 ms at `idle` (the `starter` camera), 8.8 at `dense-hub`, 8.2 at `dense-woods`, 9.7 at `overview` (`vale`) and 7.1 at `western-lake`, for 180 to 580 three.js draw calls and 0.7 to 1.3 M shadow triangles a frame.

What the comparison does and does not show:

- The same frames cost the browser's main thread about half at the starter camera and 3 to 24 % less at the other four viewpoints. That is far from the 2 to 3 ms a synthetic scene of Greyhaven's counts takes (render-engine #172): real frames spend 3.3 to 3.6 ms in render-engine's `prepare` (22 000 instances culled on the CPU in five views, about 0.9 MB of instance and joint uploads; 2.2 to 2.5 ms natively) and 1.7 ms building the frame.
- The two did not draw the same shadows: the native path drew four cascades every frame, 2 100 to 3 000 shadow draws and 4.7 to 7.0 M shadow triangles, where the three.js client draws three cascades, two of them every other frame, with casters culled by size and replaced by proxies. Since #1335 the native path uses the same controls (render-engine `c8e2c03`, below).
- GPU time is not measured in the browser here (the frame's timestamp queries are read with a blocking wait natively). Frames submitted back to back complete in 7.9 to 8.5 ms each, so the pipeline is bound by the main thread; natively the same views take 3.7 to 5.9 ms of GPU time, the three.js client 10 to 14 ms.
- Building the module with WebAssembly SIMD (`-C target-feature=+simd128`) changes nothing measurable (`prepare` 3.2 to 3.6 ms against 3.2 to 3.6 ms, one run each on render-engine `d4a5e2d`): the culling is scalar code.
- Missing from the browser frame: the interface and HUD, input, picking, audio and everything the page does besides drawing (the three.js client's whole frame is 9 to 18 ms at these viewpoints). Chromium only; Firefox was not run.

**Shadow cost controls (#1335, 2026-11-29):** render-engine `c8e2c03` (from `9adf005`, which also brings its grid-cell culling of retained instances, #183) with the browser's controls natively (`docs/NATIVE_CLIENT.md`): caster culling under 2 texels, the three far cascades every other frame, small detail in the near cascades and simplified unit proxies. One run each before and after, RTX 3060 Ti, 1280×720, another worker's GPU jobs running beside the baseline (wall times are noisy; GPU pass and `prepare` medians are the comparable figures). Shadow draws and triangles are the last frame's, so they depend on which far cascades it redrew.

| View | Native shadow pass (ms) | Native `prepare` (ms) | Shadow draws | Shadow triangles | Spike `prepare` (ms) | Spike render (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| `hub` | 2.09 → 1.22 | 2.92 → 1.18 | 2 954 → 1 739 | 7.0 M → 4.1 M | 3.76 → 2.38 | 7.68 → 6.20 |
| `woods` | 2.01 → 1.23 | 2.80 → 1.35 | 2 322 → 1 170 | 6.7 M → 4.3 M | 3.81 → 2.53 | 7.41 → 6.29 |
| `vale` | 1.46 → 0.75 | 2.56 → 1.29 | 2 166 → 934 | 4.7 M → 2.9 M | 3.64 → 2.43 | 7.33 → 6.54 |
| `lake` | 1.85 → 1.16 | 2.73 → 1.29 | 2 068 → 999 | 6.2 M → 4.1 M | 3.92 → 2.34 | 7.29 → 5.46 |
| `starter` | 2.24 → 1.08 | 2.84 → 1.47 | 2 787 → 1 697 | 6.3 M → 3.6 M | 4.12 → 2.84 | 8.08 → 7.16 |
| `crowd` (64 players) | 4.02 → 1.97 | 3.45 → 2.27 | 3 162 → 1 968 | 12.8 M → 5.4 M | 5.27 → 4.24 | 9.96 → 8.84 |

The lit passes are unchanged within noise, and `greyhaven_lighting_shots` before and after differ by at most 0.43 of 255 on average (at most 0.05 % of pixels by more than 24, faint far-cascade edges at the lake): no shadow near the camera is lost. The spike's wall time per frame stayed at 10 to 17 ms and its `Presentation::frame` rose 0.5 to 0.8 ms in that run, which this change does not touch.

## Greyhaven playable on WebGPU (#1382)

The page's WebGPU backend ([ADR 0019](adr/0019-browser-webgpu-backend.md)) beside its three.js client, in play on the local zone host: the same character at its entry (`player`) and at four of the page's debug viewpoints. Chromium 159 (Playwright, headless, ANGLE and WebGPU on Vulkan), RTX 3060 Ti, 1280×720, 2026-12-02, the Vite dev server on the same machine with other workers' builds running: single runs, so the timings are advisory.

Main-thread milliseconds per animation frame (every `requestAnimationFrame` callback of the page, medians and 95th percentiles over 280 frames at the display's 60 Hz, which both hold):

| View | WebGPU | of it the module (build + render) | three.js on WebGL 2 |
| --- | --- | --- | --- |
| `player` | 9.6 / 11.1 | 1.6 + 4.1 | 4.6 / 5.9 |
| `hub` | 10.2 / 12.7 | 1.7 + 4.5 | 4.1 / 5.4 |
| `woods` | 9.8 / 13.3 | 1.7 + 4.1 | 3.7 / 5.4 |
| `lake` | 8.6 / 10.3 | 2.0 + 4.3 | 3.3 / 5.2 |
| `vale` | 8.8 / 10.2 | 1.7 + 4.2 | 3.1 / 4.5 |

With the frame rate limit and vsync off (`--disable-frame-rate-limit --disable-gpu-vsync`) the WebGPU page reached 128 to 143 frames a second and the three.js page 430 to 495 animation frames a second at the same views. The WebGPU world drew 181 to 915 main draws and 785 to 1 696 shadow draws a frame.

What this shows and does not:

- **The three.js client is the cheaper one today**, by about half on the main thread. #1291 measured the opposite on 2026-11-28 (the three.js client's whole frame at 9 to 18 ms, at 1440×900 and other viewpoints, so not the same run). Since then the three.js client's draws were batched (#1420), while the native frame in the browser still pays wgpu's calls into WebGPU for every draw (about 6.5 a draw, render-engine #75). The two were not profiled side by side to say how much of the change each explains.
- About 6 ms of a WebGPU frame is the module (`Presentation::frame`, then render-engine's `prepare`, `encode` and submit). The other 3 to 4 ms is the page: the shared unit presenter still runs for the camera, markers and minimap, each projection is encoded whole and decoded again for the module, and the interface updates. That part was not profiled further.
- GPU time was not measured in either backend here.
- Entry: from a local server and a fresh browser profile the three.js page enabled Enter World after 2.7 s and showed the world 5.7 to 6.5 s after navigation; the WebGPU page after 7.6 to 11.8 s (fetching its 2 059 bundle files, 287 MB) and 18 to 29 s (building and uploading the zone).

The deterministic side is the `gpu-world-frame` operation of `.performance/contract.json`: a world frame calls into the module once for its camera, and once more, with one encode, on the frame that brings a projection.

### The page's share on WebGPU (#1450)

Profiled on 2026-12-02 by the same method and on the same machine, with temporary `performance.now()` timers (removed again) around each `WorldView` stage, the zone advance, the shared unit presenter's frame and the hand-over to the module. Milliseconds of the page's frame callback per world frame on WebGPU, means over 300 frames; before: medians of five views over two runs, after: of two views in one run:

| Page work on a WebGPU frame | before | after |
| --- | --- | --- |
| the local zone host's simulation (`source.advance`) | 2.0 | 2.1 |
| panels for each received projection | 0.3 | 0.3 |
| unit stage | 0.96 | 0.26 |
| of it the shared unit presenter's frame | 0.73 | 0.05 |
| hand-over of each projection (encode in `mmorpg-wasm`, copy, decode in `mmorpg-webgpu`) | 0.12 | 0.11 |
| HUD stage (bars, markers, minimap, overlay) | 0.50 | 0.47 |
| input, camera, scenery and render stages | 0.2 | 0.2 |
| whole page frame | 4.0 | 3.4 |

What the profile showed:

- **About half of the page's share is the zone simulation**, which the three.js client pays equally (2.1 ms there in the same session) and online play does not pay at all. It is not presentation work.
- **The shared unit presenter cost more on WebGPU than on WebGL 2** (0.7 against 0.27 ms): the page loads no imported models for a world it does not draw, so the presenter laid out every unit as a procedural body, and the page read those draws, all for nothing. It now lays out only where each unit stands and the camera kick (`UnitPresenter::stand`, `SharedUnits.frame` with `standOnly`), which the camera, markers and minimap read; the module poses and draws the units. `gpu-world-frame`'s `largest_frame_unit_draws` holds it at none.
- **The hand-over** is about 0.1 ms per projection, and was left as it is. The HUD costs the same on both backends.

Whole frames by the busy-hook method of #1382, three rounds alternating before and after so both see the same load, medians (p50 of each run, then the median of the three runs):

| View | WebGPU before | WebGPU after | three.js before | three.js after |
| --- | --- | --- | --- | --- |
| `player` | 16.8 | 13.5 | 24.3 | 21.9 |
| `hub` | 16.6 | 12.6 | 18.8 | 23.8 |
| `woods` | 16.2 | 11.6 | 17.1 | 17.0 |
| `lake` | 12.0 | 11.8 | 11.9 | 15.4 |
| `vale` | 15.0 | 13.5 | 16.3 | 23.0 |

The machine was far busier than for #1382 (load average 14 to 28, other workers' builds and GPU work): the three.js client, whose code did not change, moved by up to 7 ms between rounds and ran three to five times slower than in #1382's runs. These totals cannot resolve a 0.6 ms change; the stage timings above can. They should be taken again on a quiet machine before comparing the backends.

Entry, from the page's startup marks and a timer around the first hand-over (one run): Enter World is enabled about 7 s after navigation, once the bundle files are fetched; after the click the join takes 0.3 s, the module's first projection builds the zone's scene (`WorldScene::new`) for 3.8 s on the main thread, and render-engine's `FrameRenderer::preload` then uploads it for about 8 s, 12 ms a frame. Entry no longer waits for the three.js client's terrain far levels and grass seed on WebGPU, but the worker delivered them about 4.5 s after navigation, before Enter World was enabled, so that saves nothing measurable here; it matters only to a click before them. Time to the world in the three rounds: WebGPU 37.7 s before and 34.1 s after, three.js 11.7 and 9.2 s (medians, within the noise). Building the scene before Enter World was left out: the bundle files are in on the character screen, but the build would freeze that screen for about 4 s, and building it off the main thread or in slices is separate work (Atlas 6.3.i1382-3).

### Entering a warmed-up WebGPU world (#1455)

Where the seconds after Enter World went before, from a CPU profile of one entry (12.5 s of main-thread samples, same machine, Chromium 159, load average 6 to 15): almost all of it is decoding done once per page and then kept. Dressing the residents around the spawn took 2.8 s, the nature library 1.8 s, the Outpost kit 1.2 s and the ground textures 1.1 s; 3.1 s across those is transcoding KTX2 images, re-encoding them as PNG for the glTF importer and decoding them again. Building the scene took 1.9 s, creating the presentation 1.6 s, the first uploads about 2 s.

The warm-up runs that work while the character screen shows, from the moment Enter World can be pressed: the scene, the bundle data in pieces, then a hidden presentation of a throwaway zone's spawn projection, one more unit a frame, with its uploads. Single runs, 2026-12-02:

| | Before | After, warm-up finished | After, Enter World pressed at once |
| --- | --- | --- | --- |
| Enter World to the drawn world | 12.1 to 14.4 s | 0.55 to 0.7 s (five runs) | 10.6 s |
| Main-thread time of entering in the module | about 11 s | 0.05 s | what the warm-up had left |

The warm-up itself took 12.3 to 12.8 s of main-thread time in 80 to 86 pieces. The longest piece was 1.8 to 1.9 s (the nature library); five pieces took over a second (the scene 1.5 s, the Outpost kit 1.2 s, the nature library 1.9 s, the ground textures 1.1 s, the first hidden frame 1.1 s) and each resident 0.2 to 0.8 s. Each piece blocks the character screen for its length, so the turntable hitches while the warm-up runs; it starts only once Enter World is enabled, so it does not delay that. Splitting the four largest further means building those caches incrementally in the native presentation, which this change does not do.

### Streamed unit art on WebGPU (#1470)

WebGPU now fetches 993 static world files before enabling Enter World. The character-screen warm-up then requests the art needed by its spawn projection. On entry, the module requests art for the units in the live projection. The service worker caches both sets of files. Units with imported models appear when their own art is drawable, and the entry screen waits up to 30 seconds for the player's figure. Failed optional requests retry with backoff while the art is needed.

Paired single runs from PR #1479 on the reference machine (RTX 3060 Ti, local production build in Chromium), with a new Warden at the Outpost. Art sizes are decimal MB. Total art includes the three.js selection stage.

| Cold visit | Before | Streamed |
| --- | ---: | ---: |
| WebGPU bundles required to enable Enter World | 289.9 MB | 70.4 MB |
| Total art when Enter World became enabled | 292.4 MB | 103.9 MB |
| Total art after the Outpost's units settled | 292.4 MB | 152.1 MB |
| Navigation to Enter World enabled | 9.0 s | 6.4 s |
| Navigation to the drawn world, immediate click | 20.7 s | 19.1 s |
| Click to the drawn world, immediate click | 11.7 s | 12.7 s |
| Click to the drawn world, after warm-up | 0.59 s | 0.59 s |
| Navigation to Enter World enabled, 20 Mbit/s | 137.6 s | 60.4 s |
| Navigation to the drawn world, immediate click at 20 Mbit/s | 147.6 s | 86.9 s |
| Longest entry task, immediate click | 5.58 s | 2.01 s |
| Browser renderer / GPU process memory sampled at early entry | 3,785 / 569 MiB | 3,762 / 566 MiB |
| Frame time p50 / p95 / p99 at the Outpost | 6.5 / 7.8 / 8.8 ms | 6.7 / 8.7 / 9.5 ms |

The fast-link return visit transferred zero art bytes in both builds. In the corresponding three.js run, art settled at 130.6 MB, and at 20 Mbit/s Enter World became enabled at 26.1 s and the world appeared at 27.3 s. The WebGPU entry still pays for the shared humanoid art before it can draw the viewer. The immediate-click wait on the throttled link was 26.4 s. The follow-ups cover [prioritizing the viewer's figure](https://github.com/moenarch-games/mmorpg/issues/1481), [streaming static art](https://github.com/moenarch-games/mmorpg/issues/1480) and [the selection stage](https://github.com/moenarch-games/mmorpg/issues/1484). These measurements cover the Outpost on Chromium. Saved non-spawn entry, changes of selection during warm-up, and other browsers were outside this run.

### Selected character art on WebGPU (#1481)

Cold single visits in Chromium on the RTX 3060 Ti, using the same production-build server and immediate-click Warden at the Outpost as #1470. The throttled server caps total transfers at 20 Mbit/s. Main was `ab98179c`, measured against implementation commit `44271778`. Seconds run from navigation unless the row starts at the click.

| Measurement | Main, fast | Viewer first, fast | Main, 20 Mbit/s | Viewer first, 20 Mbit/s |
| --- | ---: | ---: | ---: | ---: |
| Enter World enabled | 9.2 s | 11.3 s | 62.3 s | 62.6 s |
| Click to visible world | 13.31 s | 9.83 s | 26.59 s | 5.98 s |
| Navigation to visible world | 22.6 s | 21.2 s | 88.9 s | 68.6 s |
| Art transferred when the Outpost settled | 152.1 MB | 140.7 MB | 152.1 MB | 140.7 MB |
| Longest main-thread task between click and world | 2.11 s | 3.34 s | 1.99 s | 2.40 s |

The selected Warden asked for **19,418,875 bytes across 89 files** on both links. These are WebGPU’s original file sizes. The transfer row counts actual bytes served to the entire page, including its three.js character screen and reuse from the service worker. Other units still had 16 and 19 outstanding pieces of art at entry on the fast and throttled visits, respectively. All settled. The longest selected wardrobe decode slice measured 169 ms fast and 141 ms throttled. Long tasks for the static scene and upload remain visible in the whole-entry measurement.

A sampled Chromium main-thread profile of immediate entry attributed 3.13 s inclusive to KTX2-to-PNG conversion on main and 1.11 s after the change. Resident dressing fell from 2.62 s to 0.51 s. Static textures still use the main thread. The WebGPU page now runs the same native conversion for requested character textures in a worker. It prepares the selected body, each garment mesh and each texture family in separate animation frames. Local warm-up reads the stored world and character into a disposable host and passes its player-scoped projection to the renderer. A separate picker run switched from the male Warden to a female Ranger while the Warden was still loading. The Ranger warm-up completed, then entered with 683 scene draws and zero page errors. The local-host projection test covers saved position, facing, class, hair and checkpoint tick. Online entry first learns the viewer’s authoritative location and gear when the host sends its projection.

The #1090 importer consumes decoded RGBA8 from both direct KTX2 imports and the WebGPU worker. The worker transfers the base level for model textures, and material preparation builds their mip levels as before.

### Static WebGPU art by area and detail level (#1480)

Cold production builds on Chromium and the RTX 3060 Ti, local fast link, Warden at the Outpost, immediate click. Main was `0384caab`. The server counted actual art bytes after service-worker reuse. Both runs tagged WebGPU requests by the queue that issued them. The other-page column includes the three.js picker. MB are decimal.

| Build and checkpoint | Static WebGPU MB | Viewer-priority MB | Other WebGPU units MB | Other page art MB | Total art MB | Longest page task |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Main, Enter World enabled | 70.44 | 4.15 | 0.00 | 33.43 | 108.0 | 1,369 ms |
| Streamed, Enter World enabled | 0.75 | 0.01 | 0.00 | 32.35 | 33.1 | 1,418 ms |
| Main, visible world | 70.44 | 4.15 | 13.43 | 33.43 | 121.4 | 2,400 ms |
| Streamed, visible world | 23.55 | 3.24 | 0.91 | 33.43 | 61.1 | 481 ms |

The renderer read **12.85 MB** of the transferred static files by its first drawn frame. Another 1.57 MB had been requested before that frame, and 9.13 MB was requested after drawing began but reached the browser before the measurement checkpoint. Click to visible world took 5.65 s. After another eight seconds the Outpost had transferred 110.0 MB of art across the whole page, including 39.75 MB from WebGPU's static queue. The entry total remains inside the three.js comparison range of 54–91 MB. The largest timed scene-construction slice was 114 ms (scenery generation), and 112 ms in the screenshot run. Browser task timings include work outside these construction slices.

Matched 1280 × 720 views show main on the left and streamed art on the right. The driver captured the Outpost at entry, then moved the camera to the hub, woods and lake, waiting four seconds at each. [Outpost](reviews/webgpu-static-streaming/outpost.jpg) · [Hub](reviews/webgpu-static-streaming/hub.jpg) · [Woods](reviews/webgpu-static-streaming/woods.jpg) · [Lake](reviews/webgpu-static-streaming/lake.jpg)

### Where a WebGPU frame goes in the module (#1461)

A CPU profile of steady frames in play at the entry (8 s, about 480 frames, 200 µs samples, Chromium 159, RTX 3060 Ti, 681 main and 1 644 shadow draws, 2026-12-02), inclusive main-thread milliseconds a frame:

| Where | ms / frame |
| --- | --- |
| The module's frame (`PageWorld::frame`) | 5.5 |
| render-engine `prepare` (culling 0.7, writing instances 0.7) | 1.5 |
| render-engine `encode` (about 1 ms of it calls into WebGPU: vertex buffer 0.33, index buffer 0.12, bind group 0.12) | 0.9 |
| `FrameRenderer::render` besides those: collecting the frame's instances, hashing map keys, dropping draws | 1.2 |
| `Presentation::frame` (unit draws 0.7, ambient animals 0.5, the static world 0.2) | 1.6 |
| Copying the frame for picking (`WorldPicking::present`) | 0.27 |
| The page's own frame beside it (the local zone's tick 1.2, the interface 0.4, units 0.2) | 2.5 |

Two of those were this repository's and cheap, and are gone from the profile after #1461: the copy for picking (0.27 ms; a click now picks in the kept frame) and SipHash over the frame renderer's map keys (0.52 ms: the retained nature draws are keyed by an 80-byte placement; the maps take `FxHashMap`, 0.05 ms). Together about 0.7 ms of the 5.5, a seventh. The profiles before and after were taken minutes apart on a machine whose load moved every other number by a quarter, so the saving is read from those functions' own samples, not from the totals.

What remains is render-engine's (`prepare`, and the buffer and bind-group calls that repeat the previous draw's) and the presentation's posing of units and ambient animals; neither is a small change.

### Render-engine instance uploads on WebGPU (#1482)

MMORPG adopts render-engine [#222](https://github.com/moritzbrantner/render-engine/pull/222), which reuses viewport culling storage and combines adjacent dirty retained rows and listed instances in an upload. Sparse edits still leave wide clean gaps on the GPU. The prior engine already reused consecutive material and mesh bindings.

The browser comparison kept the game at `0384caab` and changed the engine from `21ea9cc0` to the tree merged as `c2b5d475`. Chromium used the RTX 3060 Ti at 1280 × 720. Instance-buffer writes were counted over 240 frames with the zone projection held. The CPU profile columns are separate eight-second visits in live play, inclusive main-thread milliseconds per frame.

| View | Instance-buffer writes / frame | Module ms / frame | Prepare ms / frame | Encode ms / frame |
| --- | ---: | ---: | ---: | ---: |
| Outpost | 5 → 4 | 5.446 → 5.174 | 1.597 → 1.569 | 0.930 → 0.850 |
| Hub | 26 → 23 | 5.645 → 5.711 | 1.741 → 1.786 | 0.813 → 0.790 |

Draw and bind counts varied by less than one call per frame in the live visits. The live hub also varied in upload count, so the held projection is the comparison for instance writes. Paired live screenshots differed on average by less than 0.3 of 255 per color channel, and the engine's retained image-parity tests passed. Native `scale_frame` on the same GPU had median wall time 1.092 → 1.090 ms and median GPU time 1.58 ms in both builds, across three trials each. These single browser runs do not establish a general CPU time improvement.

## WebGPU character screen (#1484)

On the RTX 3060 Ti in Chromium with Vulkan, a fresh 1280 × 720 browser context visited the production bundle at `?debug&renderer=webgpu` with service workers blocked. The comparison used the default Warden at the first poll where Enter World was enabled, the stage reported its model and outfit ready, and the selected look had finished loading. The local HTTP server counted completed art responses. Code is the encoded response size of completed JavaScript and WASM resources in the page resource-timing buffer (raised to 10,000 entries). Decimal MB, one cold visit per build.

| Before pressing Enter World | Main at `ed83ec2d` | WebGPU picker |
| --- | ---: | ---: |
| Art sent by the server | 38.32 MB | 20.16 MB |
| Completed art requests | 349 | 167 |
| JavaScript and WASM | 42.50 MB | 40.38 MB |

The selected figure, worn clothing, attachments and their textures use the WebGPU world's fitted-asset cache. The existing 78 shared effect files account for 0.75 MB. The WebGL area planner and three.js world, renderer, figure-loader and texture-transcoder chunks stay off the cold WebGPU picker. The small backend selector, local simulation WASM and WebGPU presentation WASM still load. At entry the page imports its shared world view for the HUD, input and camera. Waiting on the picker gives the existing idle warm-up time to request more of the future entry view, so a later network sample includes that work.

The fitted model and authored stage pieces draw through each backend's own lighting and materials. The graphics smoke captures the Warden and a randomized female Ranger in the creator's face close-up with WebGL contexts refused. It exercises rotation, class and body changes, undo, entry and device recovery. WebGL 2 keeps its selection-stage prebuild.

### Lightweight WebGPU picker initialization

The WebGPU picker builds the authored stage geometry directly and gives its fitted character a local one-player projection. This removes the call that built a static scene and then discarded its draws. The native stage uses its existing path.

Cold Outpost visits on Chromium and the RTX 3060 Ti used the same local production server and immediate-click probe. The baseline was `d656a811`. Each column is one visit.

| Measurement | Baseline, fast | Lightweight stage, fast | Lightweight stage, 20 Mbit/s |
| --- | ---: | ---: | ---: |
| Navigation to Enter World enabled | 5.0 s | 4.6 s | 27.5 s |
| Click to visible world | 4.92 s | 5.13 s | 9.31 s |
| Navigation to visible world | 9.9 s | 9.8 s | 36.9 s |
| Longest task before Enter World was enabled | 1,715 ms | 1,376 ms | 1,468 ms |

The baseline picker profile attributed 1.71 s to its first preview call, including 0.85 s in static scene construction. The new profile did not show that constructor among the sampled hotspots. A separate content compatibility check still initialized Greyhaven on the page (0.82 s inclusive). The fast-link run showed little change in time to visible entry.

The picker transferred 40.7 MB of non-art resources on the local server. Completed WASM responses by the picker accounted for 20.05 MB for the browser world and character model, 18.71 MB for WebGPU, and 0.56 MB for settings. Both main modules are used before entry in the current design. The creator and world entry were exercised with WebGL contexts refused. A separate Chromium visit walked away from spawn, returned to character selection, reloaded, resumed the exact saved position and moved again.

### Shared Greyhaven data after the picker

The browser fetches the authored nature placements once after revealing the character. The scenery worker builds the immutable base terrain and colliders alongside the picker, and the local host and WebGPU reuse that same-build data when assembling Greyhaven. WebGPU still checks the resulting content revision.

Cold 1280 × 720 Outpost visits in Chromium with Vulkan used the same local production server, limited to 20 Mbit/s with uncompressed responses and service workers blocked. Each column is one visit, clicking as soon as the probe found Enter World enabled. The baseline uses the lightweight WebGPU stage from `b7300e6c`. Both modules use the `wasm-release` profile for `wasm32-unknown-unknown` with Rust 1.100.1.

| Measurement | Lightweight stage | Shared nature file | Shared nature file and world data |
| --- | ---: | ---: | ---: |
| Two main Wasm modules before the figure | 38.76 MB | 29.96 MB | 29.97 MB |
| Navigation to visible character | 25.3 s | 21.9 s | 21.8 s |
| Navigation to Enter World enabled | 26.5 s | 25.9 s | 24.7 s |
| Navigation to the first world frame | 36.1 s | 35.7 s | 34.3 s |

### Compiled definitions from the worker, behind the character creator (#855, 2026-12-04)

The page's content catalog (`generated.catalog()`) was one 430–640 ms main-thread task right after the figure shows: it built Greyhaven's base definition (its procedural collision meshes) and compiled the Outpost layout over it (`greyhaven_vale::layout::compile`) before validating the content. The content seed (`LocalZone.hostedContentSeed`) now carries both compiled definitions beside the base parts, each distinct static mesh once (7.1 MB instead of 3.2 MB, transferred and cached per release as before). The page assembles each definition from its parts through the same constructors (colliders, meshes, terrain), so every collider, mesh bound and spawn slot is validated again, and `seeded-content-entry`'s `definition_builds` stays 0. The spawn grid's check now tests only colliders that reach the grid's bounds (10 → 1 ms natively per definition, same result and errors), and a mesh's bounds no longer allocate per triangle. The seed's install and the catalog run as two tasks. Normal-mapped kits generate their MikkTSpace tangents in slices of about 8 ms between geometries instead of one ~175 ms task (same tangents).

`scripts/profile-browser.py --creator` (#1531's profiler, `--angle gl-egl`, RTX 3060 Ti, 1280 × 720, WebGL 2 default), three interleaved cold pairs on `b0dd31d7` at a load average of 2.2–3.7:

| Creator journey | Main | This change |
| --- | ---: | ---: |
| Idle turntable: longest task / missed refresh intervals / rAF p99 | 437–513 ms / 89–98 / 167 ms | 182–183 ms / 69–79 / 133–150 ms |
| Drag: missed refresh intervals / rAF p99 / long-task total | 62–68 / 117–133 ms / 1231–1287 ms | 49–51 / 50–83 ms / 915–956 ms |
| Whole journey: rAF p50 / p95 / p99, missed refresh intervals | 16.7 / 33.4 / 100 ms, 240–255 | 16.7 / 33.3–33.4 / 83 ms, 199–209 |
| Navigation to Enter World enabled | 3.25–3.47 s | 2.88–3.02 s |

In a node replay of the page's wasm (V8), `catalog()` after the seed went from 117–375 to 71–108 ms. What remains of it is the content's own validation (`ZoneContent::new`: unit bodies against the colliders, the simulation fingerprint). Still open on the idle turntable and drag: the idle heightfield prepare (~180 ms, `IdleRequestCallback`), the scenery compose after the catalog (~170 ms, which validates the base definition's content again), the prebuild slices (140–200 ms) and a 330–390 ms turntable frame after a prebuild prepare.

### WebGPU character screen before the simulation

The page uses the WebGPU module's character bindings for the roster, stored looks and creator. It starts the simulation and wire module download once the figure has shown, with the existing timeout for a figure that never loads. The Chromium graphics smoke holds the simulation response while it rotates the character, randomizes a new look and undoes the edit.

One cold visit per build used the same Outpost, Chromium and 20 Mbit/s uncompressed server setup as above. The baseline was `afd301ca`.

| Measurement | Before | With WebGPU picker bindings |
| --- | ---: | ---: |
| Main Wasm requested before the figure | 29.97 MB | 14.58 MB |
| Navigation to visible character | 21.8 s | 15.3 s |
| Navigation to Enter World enabled | 24.7 s | 24.7 s |
| Navigation to the first world frame | 33.8 s | 34.4 s |

## WebGPU unit and animal poses (#1483)

The page tests imported figures and animals against the camera's side planes with padding for the body and its gear. Within 18 m it samples changing poses every frame, from 18 to 45 m at 20 Hz, and beyond 45 m at 8 Hz. Held draws follow the current world transform. A settled ordinary idle can hold its sample while its clock advances. Chores, grazing, gestures and blends keep their animation. A figure returning to view samples the current clip immediately. Posed picking geometry, labels and channel hands use the same sample as the body.

Chromium on the RTX 3060 Ti profiled the Outpost in live play at 1280 × 720. Each eight-second visit waited for zero pending unit art and for requested files to arrive before the profiler's five-second warm-up. These are inclusive main-thread milliseconds per rendered frame from one visit per build.

| Outpost CPU | Main at `7f2d4bdb` (487 frames) | Camera-aware poses (486 frames) |
| --- | ---: | ---: |
| WebGPU module frame | 4.685 | 3.459 |
| Presentation frame | 1.663 | 0.869 |
| Unit draws | 0.691 | 0.318 |
| Animal draws | 0.526 | 0.099 |

Both visits finished with 614 camera draws. A preliminary profile taken while resident meshes were still decoding measured 4.615 and 5.061 ms per module frame respectively. The steady comparison describes the loaded view. The deterministic `webgpu-pose-frame` workload counts skeleton walks on the actual page presentation at four Outpost crowd sizes and compares picking geometry across a camera turn away and back.

## Character creator frame cadence (#855, 2026-12-04)

`scripts/profile-browser.py --creator` drives the default WebGL 2 picker from the moment the figure shows (`vale:character-shown`), while the world prepares behind it: four seconds of idle turntable, a three-second pointer drag, every class, both sexes, rapid and settled hairstyle changes, hair colours, every face select option, next and back through the creator steps, Randomize and Cancel. Each phase reports `requestAnimationFrame` intervals (p50/p95/p99), missed refresh intervals (an interval of n refresh periods misses n − 1), long tasks, the longest animation frames with their scripts, and the time from an appearance input to the first frame that draws the whole selected look (`selectionStage()` ready, outfit shown, look no longer loading). `--creator-cpu` adds one V8 sampling profile per phase for attribution; its phase switches cost about 200 ms each, so pacing comes from runs without it. `--trace` adds a Chromium trace.

**Measured causes on `b0dd31d7`.** Chromium 159 headless with `--angle gl-egl` (`KHR_parallel_shader_compile` exposed), RTX 3060 Ti, 1280 × 720, local production build, cold visits:

- Every hairstyle, hair colour, face option and Cancel cost one 40–50 ms frame: the presenter dropped the old figure and disposed its materials before the new figure first drew, so three deleted the figure's programs and linked identical ones again on the main thread (`getProgramInfoLog` on first use, 290–340 ms per phase in the CPU profiles).
- Each selection prebuild prepare compiled the turntable figure under the world's 19 point lights. The light count is a shader define, so the next turntable frame linked the figure's stage variant again (7 programs, about 70 ms in one frame, after every prepare).
- Background world preparation during the idle turntable and drag: the page content catalog (`generated.catalog()`, `greyhaven_vale::layout::compile`, 430–640 ms in one task), the idle heightfield prepare (`prepareHostedPhysics`, 190–380 ms), prebuild slices (static parts, compose and prepare, 140–220 ms each), tangent generation for normal-mapped art (`import.then` into MikkTSpace, about 175 ms), and after each prebuild prepare a 230–270 ms turntable frame whose new shadow program waits behind the prepare's queued compiles.
- Class and sex changes load new outfits and bodies (new textures and programs), 100–150 ms frames and 170–300 ms median input to visible change.

**Change.** A dropped unit's materials are disposed two updates later (`QuaterniusUnits`), so a changed look's new figure reuses the linked programs. The selection prebuild's prepare leaves out the turntable's figure: the player enters the world as a new unit, whose programs Enter World's own prepare links, and a selection frame would put the figure back to its stage variant anyway. No scheduler, cache or loader was added. A look change does not trigger another prebuild prepare (checked: the prepare count stays at 2 over five hairstyle changes). WebGPU's picker and the native client are unaffected.

Three interleaved cold runs per build at a load average of 3–5 (another worker compiling), medians or per-run values:

| Creator journey | Main `b0dd31d7` | This change |
| --- | ---: | ---: |
| rAF interval p50 / p95 / p99, whole journey | 16.7 / 33.4 / 100–117 ms | 16.7 / 16.8–33.3 / 100 ms |
| Missed refresh intervals, whole journey (≈ 930 frames) | 233–237 | 173–182 |
| Hair, colour and face phases: missed intervals / longest frame | 32–35 / 50 ms | 0 / 16.8 ms |
| Next/back phase: missed intervals | 0–1 | 0 |
| Cancel phase: missed intervals / longest frame | 4–5 / 67 ms | 0 / 16.8 ms |
| Class and sex phases: missed intervals | 35–37 | 24–27 |
| Idle turntable and drag: missed intervals / longest task | 153–156 / 482–506 ms | 142–152 / 423–509 ms |
| Input to visible change, hairstyle / colour / face (p50) | 47 / 43 / 47 ms | 15 / 15 / 14 ms |
| Input to visible change, class / sex (p50) | 186 / 296 ms | 171 / 252 ms |
| Navigation to the shown figure | 1.69–1.95 s | 1.69–1.92 s |

Earlier runs at loads of 1.6–8.7 agreed for the appearance phases (0–2 missed intervals against 35–77). Randomize picks a different look each run, so its numbers are not comparable between runs.

**Remaining.** The idle turntable still stutters on the page content catalog (one task of about 0.5 s, built inside a Rust `OnceLock`; since seeded from the world-build worker, see [Compiled definitions from the worker](#compiled-definitions-from-the-worker-behind-the-character-creator-855-2026-12-04)), the heightfield prepare, the prebuild slices, tangent generation on the main thread (since sliced, same section), and the shadow-program link that waits behind each prebuild prepare. Class and sex changes still link their new outfits' programs and decode their textures on first use; predictive fetch and decode of neighbouring options was not attempted, because the measured stutter was relinking rather than waiting on the network.

### The turntable after a prebuild prepare, and the scenery in steps (#855, 2026-12-04)

**Measured causes on `71e7cf42`** (same profiler and machine, WebGL program calls and three's program cache keys traced in a patched copy of the bundle):

- The turntable frame after each prebuild prepare spent 270–320 ms in `getProgramInfoLog`. The prepare's `renderer.prepare` applies the world's environment (three's fog, sun and sky light) to the renderer's shared scene, and the turntable resubmitted its roots with `renderImportedRoots`, which draws a whole frame without applying an environment. Under the world's fog the figure's shadow and lit materials took six new program variants (source identical to the stage's, cache key differing only in fog), linked synchronously behind the prepare's ~70 queued parallel links.
- The page's presentation scenery (`hostedScenery`, first used by `seedTerrainGrids` or `reliefAt`) was one 180–200 ms task: the base scatter (~160 ms, of which `basin_rim::covers` walked every triangle of the rim rock's segments for each scattered prop, ~53 ms, and the base content's validation ~28 ms) and the layout (~33 ms, of which ~25 ms validated the hosted Vale content again, which the catalog had just built).

**Change.**

- After a prebuild prepare the turntable restores its stage with its own `renderer.prepare` of the frame it draws (its roots, the kept entry view and no environment), which finds its programs linked and draws nothing; the selection frame then draws as before. No extra frame is drawn under the world's environment.
- The page builds the scenery in the existing `SceneryBuild` steps (`advanceHostedScenery`), one task each, before the terrain grids. The hosted Vale's layout reads its revision from the validated `greyhaven_vale::content()` (`layout::compose_hosted`), and `basin_rim::rock_top` skips a face whose XZ bounds miss the point. The scenery is byte-identical (stable hash unchanged; a test compares the stepped and hosted builds with the plain composition, and the indexed rock top with the mesh walk). Native and the worker take the same path.

Five interleaved cold pairs on this machine at a load average of 3.9–10.6 (another worker compiling), `profile-browser.py --creator --angle gl-egl`, 1280 × 720:

| Creator journey | Main `71e7cf42` | This change |
| --- | ---: | ---: |
| Drag: longest task (per run) | 238–340 ms | 179–331 ms (median 316 → 205) |
| The post-prepare frame's main-thread link wait / programs linked by turntable draws | 270–320 ms / 6 | 0 / 0 |
| Scenery: longest task | 178–184 ms | ≤ 142 ms (base scatter ~123 ms in a CPU profile, layout ~10 ms) |
| Idle: longest task (the heightfield prepare) | 185–215 ms | 184–255 ms |
| Whole journey: rAF p50 / p95, missed refresh intervals | 16.7 / 33.3 ms, 161–176 | 16.7 / 33.3–33.4 ms, 155–205 (one overloaded run 282) |
| Navigation to Enter World enabled | 3.03–3.25 s | 2.91–3.17 s (overloaded run 5.4 s) |

Over the 1.5 s after the first prebuild prepare (three idle runs each), the longest frame went from 417–500 to 283–350 ms, but the missed refresh intervals stayed at 36–68 (36–49 before): a Chromium trace shows the page's main thread mostly idle then while the GPU process's main thread is saturated for about 350 ms, about 90 ms of it the prepare's 29 program links and most of the rest its texture uploads. The display frames wait on that. Immediate Enter World at a load of 9.5–22 (`--entry immediate`): Enter to world 6.4 / 7.0 → 5.9 / 7.2 s cold and 4.4 / 5.5 → 4.0 / 3.6 s on reload, no slowdown within that noise.

**Remaining.** The GPU process's work after each prebuild prepare (links and uploads issued in one go; spreading them needs a prepare and upload in bounded chunks, in the renderer or the prebuild), the heightfield prepare (one 185–255 ms task of software `hypot`/`fma` in physics-engine's `PreparedHeightfield3::try_new`; splitting it or preparing it off the page needs a physics-engine API), the scenery's base scatter (~120 ms with the base content's validation), the prebuild's static parts (realizing the seeded scene ~100 ms, decoding it ~150 ms, the ground ~140 ms), its first compose round (~150 ms) and its prepare (~190–330 ms), the catalog's content validation (~70–100 ms), and the class and sex outfit loads. Predictive neighbour-option fetch was not attempted: no measured stall waited on the network.

### The prebuild prepare's programs, paced over frames (#855, 2026-12-04)

**Measured cause on `85f61e26`** (WebGL calls wrapped in an init script, Chromium trace with the GPU service categories, idle turntable): each selection prebuild prepare creates every program of the entry view in one synchronous call, about 68 for the first prepare and 14 for the second (~130 ms after it). Their compiles and links reach the GPU process together; its main thread translates each shader (`ShaderTranslateTask`, about 0.13 ms per thousand characters of source: 5–7 ms for a lit fragment shader of ~40,000 characters) and links each program (`DoLinkProgram`, 2–4.7 ms) on the same thread, 350–450 ms in all, 100 % busy for about 300 ms, while the page's main thread idles and the turntable's frames wait on the GPU process. The prepare uploads almost no textures (the world's textures were uploaded earlier); the trace attribution to uploads in the previous section was the links' translation.

**Change.** The prebuild prepare runs inside `GreyhavenLighting.pacedPrepare`, whose `PacedLinks` (`web/src/world/paced-links.ts`) holds the shader compiles and program links that prepare creates on the WebGL context (only with `KHR_parallel_shader_compile`, where three reads nothing of a program before its first use but its completion status). After each animation frame (`requestAnimationFrame`, then a task, then `gl.flush`) it issues held programs in creation order within `FRAME_BUDGET` (80,000 characters of shader source plus 20,000 per link, about 10 ms of the GPU process's main thread here), always at least one: a lit program alone, or two shadow-depth programs. A held program reports itself incomplete, so the prepare's promise resolves once the last one linked. Any other call on a held program (its first use, a draw, a status or log query) first issues it and those held before it, so a frame that draws with one is unchanged; a held program deleted before its turn (its material disposed) is never issued; a hidden page issues the rest at once, and Enter World's `prepare` issues the rest at once before it prepares its first frame. The overrides are own properties of the context only while something is held. Nothing else is held: the turntable, Enter World's own prepare and the world's frames create programs as before. `paced-program-links` in `.performance/contract.json` bounds it (no compile or link during the prepare, at most two programs a frame, none over the budget beyond the first, frames linear in the programs), and `?debug`'s `loadingReport().prebuild.pacedLinks` reports it.

`profile-browser.py --creator` gains `afterFirstPrepare`: frame pacing over the 1.5 s from the first prebuild prepare's start (`vale:prebuild-prepare`, a new startup mark), which stays comparable now that `vale:prebuild-prepared` comes later. Measured against main with that mark only, `--angle gl-egl`, 1280 × 720, RTX 3060 Ti, interleaved, load 1.3–8 (another worker ran load tests; idle traces at 6–12):

| Creator | Main + mark | This change |
| --- | ---: | ---: |
| 1.5 s from the first prepare's start (5 journey runs, mostly drag): missed refresh intervals | 30–59 (median 34) | 12–27 (median 17) |
| Same window: longest frame | 233–383 ms (median 283) | 50–183 ms (median 167) |
| Same window, idle turntable (3 runs): missed / longest frame | 32–54 / 367–517 ms | 13–51 / 83–417 ms |
| GPU process main thread over that window (3 idle traces): busy / 100 ms buckets ≥ 90 % busy | 588–771 ms / 4–5 | 729–782 ms / 2–3 |
| Whole journey: rAF p50 / p95 / p99, missed refresh intervals (median of 5) | 16.7 / 33.3 / 100 ms, 145 | 16.7 / 33.3 / 83 ms, 137 |
| Navigation to Enter World enabled | 2.94–5.55 s | 2.83–4.47 s |
| First prepare's start to `prebuild-prepared` | 0.53–1.1 s | 1.1–1.6 s |
| Immediate Enter World to world, cold / reload (2 pairs) | 3.48, 3.41 / 3.34, 3.06 s | 3.42, 3.72 / 2.81, 3.20 s |
| Warmed Enter World to world, cold / reload (3 pairs) | 2.03–2.16 / 1.93–2.25 s | 2.16–2.18 (one 3.82 at load 8) / 1.95–2.19 s |

The GPU process does the same work, spread: it no longer runs a 300 ms block. The whole journey's missed intervals hardly move, because the window is a small part of the journey and the other causes remain. In the idle run with a 417 ms frame (load 11) that frame was the prepare's own synchronous main-thread part, before any program reached the GPU process.

**Remaining.** The prepare's synchronous main-thread part (three's compile walk over the entry view and the lighting's passes, 180–400 ms under load), the second prepare's programs (paced too, one lit program a frame still costs the GPU process ~10 ms), about nine programs per prepare created outside the paced call, the heightfield prepare (needs a physics-engine API), the scenery base step, the prebuild's static parts and compose, catalog validation, class and sex outfit loads, and the WebGPU picker, native and memory measurements. WebGPU and the native client are unaffected; without `KHR_parallel_shader_compile` nothing is held.

## Load graph (#1810)

One plan of what each client loads, prepares and warms on the way into the world, in tiers (T0 picker, T1 entry, T2 spawn area, T3 neighbouring areas, T4 rest), and a tracker of what the loaders did with it ([ADR 0024](adr/0024-load-graph.md), `mmorpg_presentation::load_graph`). It observes only; what loads when is unchanged until #1811.

- **Browser:** `?loading` shows the overlay, F2 toggles it, Shift+F2 saves the JSON export. `loadingReport().loadGraph` (under `?debug`) holds the export; `scripts/profile-browser.py` stores each checkpoint's as `load-graph-<visit>-<checkpoint>.json` beside `--out` and keeps the summary in the report.
- **Native:** F2 or `MMORPG_LOAD_OVERLAY=1`; Shift+F2 writes `MMORPG_LOAD_REPORT` (default `load-graph.json`), which the first world frame also writes when the variable is set.
- **Work:** `load-graph-tracking` in `.performance/contract.json`, measured by `mmorpg-presentation`'s `presentation_work` example: a summary visits every plan node a fixed number of times however many reports came before, and the timeline keeps at most 8 192 state changes. Per frame the page checks the three.js program list's length and, while the overlay shows, summarises at most four times a second.

### Entry tier first (#1811, 2026-12-10)

There was one batched GPU run, under the gpu-timing lease, in Chromium (1440×900). It compared a dist built from main (`before`) with this change (`after`), each entered as soon as Enter World was enabled, with two runs per side. The native client was a debug build against a local host, and Enter World was pressed after 2 stage frames (`immediate`, as main prepares only from Enter World) or after 1500 (`prepared`). **The timings are contaminated:** the desktop browser's GPU process ran throughout. Evidence is on the `evidence/1811-load-graph` branch.

| Client | Enter World → first world frame, before | after | What changed at Enter World |
| --- | --- | --- | --- |
| WebGL 2 | 2.5 s, 2.0 s | 2.3 s, 2.8 s | T1 49/76 and 40/76 done before, 67/73 after (all but the pipeline families no loader reports); T2 99/137 before, 137/137 after. The kits around the spawn no longer arrive after entry. Program compiles still dominate the first frame (1.2–1.8 s, #1812). |
| WebGPU | 6.3 s, 8.9 s | 6.3 s, 7.8 s | Unchanged path: its own entry and warm-up; terrain tiles are built twice (#1807). |
| Native (debug) | 26.6 s, 28.7 s (`immediate`) | 14.4 s, 10.5 s (`prepared`) | The scenery, static world and libraries (13–16 s, 3.5 s) are built on the stage. What remains is the composed first view (6.5–8 s) and its upload (3–5 s). |

### The entry's programs warmed on the picker (#1812, 2026-12-10)

This was one batched GPU run under the gpu-timing lease, in Chromium at 1440×900, WebGL 2. Runs alternated a dist without the picker's figure warm-up (`before`) and with it (`after`), each entered 6 s after Enter World was enabled. The native client was a debug build, launched twice against one fresh driver shader cache. **The timings are contaminated:** the desktop browser's GPU process ran throughout. Evidence is on the `evidence/1812-load-graph` branch; `scripts/check-load-graph.py EXPORT` reports the late programs of an export.

| | Before | After |
| --- | --- | --- |
| WebGL 2: Enter World → playable | 2411 ms, 2297 ms | 1478 ms, 1451 ms |
| Programs compiled by Enter World's prepare | 35 | 0 |
| Programs compiled on the first world frame | 22 | 16 (instanced, batched and a few skinned variants) |
| Programs warmed on the picker (skinned) | 27 | 59 |
| Native pipeline warm-up (first launch / second launch, driver cache only) | 4961 ms | 1125 ms |

## Loading blocks the page (#1919, 2026-12-15)

Owner target: no main-thread task over 100 ms from page open through 8 s in the world, on both renderers, cold and reload. `profile-browser.py --entry` now keeps each checkpoint's longest animation frames with their scripts, and `--trace` traces both visits from page open. The attribution below came from those and from a V8 CPU profile of an unminified build.

**Causes removed.**

- The selection screen built Greyhaven's content on the page before the world-build worker's seed arrived. Its first lit frame asked the built scenery whether the zone is Greyhaven (`sceneLight`, 2.3 s), and the figure's equipment tables resolved the chore table's settlement days (`Chores::get`, which builds the terrain, 0.56 s). With the terrain built, `seed_base` refused the worker's seed and the page rebuilt the content too. Both now answer without building, and `seeded-content-entry` plays those calls before it seeds.
- The load graph's program log read each new program's shader source, which made `PacedLinks` issue every program held before it: all 160 of the prebuild prepare in one turntable frame, followed by a 10.7 s link-status wait. Reading a source now issues nothing, and an early use issues only that program.
- Enter World issued its programs all at once. The lighting's prepare polls link status, and each query waited on the main thread for the GPU process to get through everything issued before it (1.3 s). Enter World's links, the prebuild's held ones and the kits arriving with it are now paced. A batch is about 35 ms of the GPU process, and the next one goes once a fence shows the GPU process has passed the batch two back.
- The prebuild's prepare slice also made the expected entry's projection and its figures (1.5 s). Each is now an idle slice of its own. Enter World builds the static parts it still needs one per task. World frames make new unit figures within 8 ms; Enter World's prepare still makes all of them.

**Measured.** One batched run per side, `--angle gl-egl`, 1440×900, RTX 3060 Ti. Main was 42426baa. The only other GPU apps were the desktop's and an idle Blender. Each cell shows long tasks / over 100 ms / longest / total, in ms.

| Journey | WebGL 2 before | WebGL 2 after | WebGPU before | WebGPU after |
| --- | --- | --- | --- | --- |
| Cold: page open → picker | 21 / 12 / 2038 / 5903 | 24 / 13 / 432 / 3308 | 9 / 5 / 970 / 1953 | 9 / 5 / 960 / 1962 |
| Cold: Enter World → first frame | 14 / 12 / 10756 / 15388 | 17 / 13 / 646 / 3967 | 21 / 12 / 723 / 3879 | 21 / 13 / 708 / 3512 |
| Cold: first 8 s | 10 / 1 / 103 / 701 | 11 / 1 / 130 / 867 | 16 / 5 / 290 / 1550 | 18 / 6 / 236 / 1651 |
| Reload: page open → picker | 20 / 9 / 1471 / 3944 | 23 / 9 / 396 / 2958 | 8 / 5 / 763 / 1624 | 8 / 5 / 815 / 1650 |
| Reload: Enter World → first frame | 10 / 8 / 1408 / 3438 | 15 / 11 / 732 / 3763 | 17 / 11 / 717 / 2669 | 20 / 12 / 512 / 2819 |
| Reload: first 8 s | 12 / 6 / 139 / 1151 | 10 / 3 / 104 / 868 | 12 / 4 / 368 / 1482 | 12 / 4 / 358 / 1436 |
| Creator journey (all phases) | 44 / – / 1659 / 10361 | 49 / 25 / 615 / 7192 | 20 / – / 1019 / 3594 | 21 / 13 / 977 / 3645 |
| Page open → first world frame, cold / reload | 33.4 / 18.5 s | 20.7 / 16.8 s | 25.1 / 11.2 s | 15.7 / 11.4 s |

The before side's immediate Enter World reached the picker's button only after the 10.7 s stall, and by then its prebuild had prepared. Its `playableMs` (1736 / 1097 ms) is therefore a warmed entry. Warmed after this change, WebGL 2 took 1249 / 1115 ms. Immediate after, with the prebuild still running, it took 3118 / 2442 ms. WebGPU `playableMs` went from 8837 / 7408 to 8718 / 7701 ms.

**Remaining over 100 ms after this first part**, each one task (part 2 below takes up rows in this repository):

| Work | Time | Where it would be fixed |
| --- | --- | --- |
| First world frame's geometry and texture uploads (`bufferData` 190 ms, `compressedTexSubImage2D` 75 ms) | 600–900 ms | an upload-ahead in the renderer (3d-lab or render-engine) |
| Enter World's prepare: three-lighting's `prepare` creating the world's programs in JS, and the frame's unit figures | 700 ms | render-engine `prepare` over root subsets |
| `StaticScene::from_skeleton` → `Tiles::with_weights` (prebuild static part 0) | 400 ms | resumable tile building, or tiles from the worker |
| Prebuild warm steps: `entryProjection` (a read-only zone copy) and the entry's figures | 330 / 530 ms | the projection in the world worker; figures one per slice |
| Physics prewarm: `PreparedHeightfield3::try_new`, of which two `f64::hypot` per triangle run as soft-float `hypot`/`fma` in wasm32 | 330 ms | rust-kernels (changes physics results in their last bits) |
| Prebuild compose rounds, `buildSceneryScene`, `Ground`, `BatchedScenery`; kit loads (`BatchedRoots` casters, `InstancedLevels`, tangents) | 110–300 ms each | slicing inside each builder |
| Join: `LocalZone.withWorldSeed` / `fromCheckpoint` | 260–630 ms | zone creation in steps |
| WebGPU: the world module's frames while it prepares the scene and units (`mmorpg_webgpu`), and the worker-answer continuations: world creation, the picker's warm with its projection (960 ms), and the scene seed with the first static part (520 ms) | 100–960 ms | mmorpg-webgpu and the WebGPU warm |

### Part 2: the picker's derived work off the page or in pieces (#1919)

**Causes removed.**

- The expected entry's projection (a read-only zone copy, 330 ms on WebGL 2 and most of WebGPU's 1 s picker warm) is made by the world-build worker. The worker stays until Enter World, answers from when its content is in, between its later steps, and the page makes the projection itself only without a worker. `seeded-content-entry` now also checks that a seeded page's projection equals the building instance's, byte for byte.
- The entry's warm figures are made in prebuild slices of 25 ms (`QuaterniusUnits.warmStep`), not 0.5–1 s in one. The prebuild waits, unsettled, while the projection is on its way.
- The terrain tiles build in pieces (`TilesBuild`, at most 48 tiles a piece): the page realizes its seeded scene one piece per prebuild slice (`advanceStaticScene`, 14–38 ms each, 400 ms in one before), and the WebGPU warm's "terrain layers" step (713 ms in one frame) runs in the same pieces. The WebGPU warm decodes the scene seed in a piece of its own.

**Measured.** One batched run per side, `--angle gl-egl`, 1440×900, RTX 3060 Ti; the other GPU apps were the desktop's, an idle Blender and a browser. The before side is main 39917e18, the after side this branch on e31bd9cd, which takes rust-kernels#266 (#1921). Each cell shows long tasks / over 100 ms / longest / total, in ms. The machine's WebGPU adapter disappeared during this work (Chromium found none, with any flags), so the WebGPU side has no after.

| Journey | WebGL 2 before | WebGL 2 after | WebGPU before |
| --- | --- | --- | --- |
| Cold: page open → picker | 22 / 13 / 402 / 3043 | 21 / 12 / 284 / 2482 | 11 / 6 / 1001 / 2733 |
| Cold: Enter World → first frame | 17 / 14 / 1311 / 6588 | 16 / 9 / 908 / 3534 | 23 / 15 / 713 / 3903 |
| Cold: first 8 s | 17 / 5 / 188 / 1533 | 9 / 1 / 155 / 730 | 26 / 9 / 453 / 2872 |
| Reload: page open → picker | 27 / 15 / 426 / 3922 | 20 / 8 / 241 / 2310 | 8 / 5 / 859 / 1901 |
| Reload: Enter World → first frame | 15 / 11 / 750 / 3724 | 15 / 8 / 732 / 3025 | 21 / 13 / 668 / 3354 |
| Reload: first 8 s | 10 / 1 / 111 / 859 | 10 / 1 / 123 / 827 | 11 / 5 / 301 / 1442 |
| Creator journey (all phases) | 55 / 25 / 635 / 8031 | 49 / 20 / 560 / 5849 | 26 / 13 / 990 / 4343 |

`playableMs` on WebGL 2, cold / reload: warmed 1483 / 1683 → 1581 / 1551 ms, immediate 6079 / 2358 → 4321 / 2585 ms. The physics prewarm's task went from 327–375 ms to 137 ms.

**Remaining over 100 ms on WebGL 2**, each one task:

| Work | Time | Where it would be fixed |
| --- | --- | --- |
| Enter World's prepare: three-lighting's `prepare` creating the world's programs in JS, and the frame's unit figures | 0.9–1.2 s | render-engine `prepare` over root subsets |
| First world frame's geometry and texture uploads | 720–810 ms | an upload-ahead in the renderer (3d-lab or render-engine) |
| Join: `LocalZone.withWorldSeed` / `fromCheckpoint` (`ZoneSimulation`'s authored collision world and spawns in one constructor) | 360–420 ms | a resumable zone constructor in `mmorpg-core` |
| Physics prewarm (`PreparedHeightfield3::try_new`, after rust-kernels#266) | 137 ms | the heightfield prepared in pieces, or in the worker |
| One warm figure's creation (`instantiate` and the merged meshes), and presenting the entry's units | 80–105 ms | inside the figure's creation |
| The first compose round: the terrain and group streams build every wanted near level on their first update | 285–295 ms | a first update spread over the compose rounds (`Streamer::update_entry` with `eager` false) |
| The selection screen's first frames at page open, before the world module loads | 100–280 ms | not yet attributed |
| `buildSceneryScene` (the layout's JSON and groups), `Ground`, `BatchedScenery` | 90–200 ms | slicing inside each builder |
| `createLocalWorld` and the world build's steps on the page | 105–135 ms | not yet attributed |
| World frames right after the first one | 100–250 ms | not yet attributed |

### Part 4: the zone join in steps (#1919)

Part 3 (#1923) took Enter World's prepare into steps through render-engine's `Lighting.prepareSteps`.

**Causes removed.**

- **The zone join** (`LocalZone.withWorldSeed` / `fromCheckpoint`, 260–630 ms in one task) builds in tasks of its own. `mmorpg_core::ZoneBuild` adds the authored colliders a slice per step, then the rest of the static world with its response lanes, then the physics query tree, and finishes the zone fresh, restored or carried. The page's `LocalZoneBuild` runs as many 1,000-collider calls in a task as 25 ms allow. Every zone constructor is this build finished at once, so a zone built in steps is the one built at once. `a_world_built_in_steps_is_the_world_built_at_once` checks it byte for byte in the canonical snapshot, fresh and from a checkpoint, before and after play.
- **Authored shapes prepared once.** The zone and its response lane each prepared every mesh's BVH and rock's hull: 4,910 preparations in Greyhaven. They now share one preparation per distinct shape (1,498), cached per process like the terrain (#869). physics-engine admits a prepared shape exactly as its desc.
- **The physics prewarm in parts.** It prepares the terrain (the grid's description, the grid, each fine patch) and then the shapes, as many calls per idle slice as its deadline allows. Its longest slice is the grid alone: 83 ms, against 110–139 ms for the whole terrain in one before. The join then admits everything prepared. The engine's query tree, which the first creature's spawn built, is a build step of its own.
- Work contract: `local-zone-build` (`zone_build_work`). The join prepares no shape after the prewarm.

**Measured.** One batched run per side, `--angle gl-egl`, 1440×900, RTX 3060 Ti. Other GPU apps: the desktop's, an idle Blender, a browser and an image viewer. Before is main d11720c0. After is this branch, re-run at load 2.5–3.7, because a first after run at load 12–22 (other agents) was contaminated. Each cell shows long tasks / over 100 ms / longest / total, in ms.

| WebGL 2 | before | after |
| --- | --- | --- |
| Cold: page open → picker | 19 / 12 / 301 / 2417 | 21 / 10 / 293 / 2521 |
| Cold: Enter World → first frame | 15 / 9 / 423 / 2322 | 16 / 7 / 300 / 1860 |
| Cold: first 8 s | 11 / 3 / 165 / 981 | 9 / 2 / 125 / 678 |
| Reload: page open → picker | 22 / 8 / 255 / 2486 | 23 / 8 / 262 / 2412 |
| Reload: Enter World → first frame | 17 / 10 / 401 / 2264 | 15 / 8 / 308 / 1715 |
| Reload: first 8 s | 9 / 1 / 107 / 761 | 9 / 1 / 110 / 723 |
| Warmed cold / reload: Enter World → first frame | 20 / 9 / 425 / 2672, 10 / 4 / 309 / 1323 | 11 / 3 / 311 / 1195, 11 / 2 / 291 / 1059 |
| Creator journey (all phases) | 44 / 17 / 570 / 5723 | 44 / 13 / 277 / 4266 |
| WebGPU creator journey | 18 / 13 / 255 / 2477 | 19 / 11 / 254 / 2316 |

`playableMs`, cold / reload: immediate 4773 / 2937 → 4378 / 2728 ms, warmed 1565 / 1354 → 1210 / 1157 ms. The machine's WebGPU adapter was back (NVIDIA Ampere). WebGPU's immediate Enter World never left "Preparing the world…" within 120 s on either side, so its entry journeys have no numbers.

**Remaining over 100 ms on WebGL 2**, attributed with a V8-sampled trace of an unminified build. Each is one task:

| Work | Time | Where it would be fixed |
| --- | --- | --- |
| Prebuild idle slices: `buildSceneryScene` with `staticSceneVertices`, `Ground`, `BatchedScenery`, and the first compose round (grass `FieldStream`, `Ground`, the batched-scenery stream) | 160–340 ms | slicing inside each builder; a first stream update spread over the compose rounds (`Streamer::update_entry`, eager off) |
| The selection screen's first frames: `getExtension` and first-use waits on the GPU process while its programs link | 200–480 ms | paced first uses (render-engine) |
| `createLocalWorld` and scenery decoding (`decodeTerrain`, `occluders`), content building on the page (`ZoneContent::new`, `advanceHostedScenery`) | 110–170 ms | the content and scenery from the world-build worker in pieces |

Since then the page parses a model's motion JSON once (`ModelMotions`) and every unit presenter shares it. Each new
presenter used to parse it twice in its first frame, 20–40 ms. The gain is not measured.

The finish of a carried checkpoint (content changed since the save) no longer builds the static world twice: it restores
onto a copy of the stepped build's world. Natively that took it from 56–71 ms to 35–38 ms on a busy machine; not
measured in the browser.

A unit presenter shares the static world's scenery (`hosted_scenery`) instead of copying it. A copied `Scenery` starts
without its derived grids, so each new presenter derived the whole terrain again on the page's main thread: 1,264 ms in
one prebuild slice at the picker (load 25), 10 ms since (load 19), one reload each. Enter World makes its own presenter
the same way. The WebGPU page and the native client share theirs too.

The selection screen's prebuild builds the static scene and its first view in shorter slices. The decoded scene's layout
is parsed, its buffers copied and the scene built in a slice each. The ground's far levels are placed for 25 ms a slice.
The first compose rounds fill the static groups, the near ground and the grass from empty one kind a round; a world frame
still fills all three at once. Milliseconds over five reloads of each page in turn on the GPU machine (load 15–27, other
applications on the GPU), fastest–slowest:

| Prebuild slice | Before | After |
| --- | --- | --- |
| Decoded scene | 216–387 | layout 69–235, buffers 94–134, build 78–148 |
| Ground's far levels | 203–338 | 25–42 each, the last 43–98 |
| First compose | 322–438 in one round | 90–169, 133–221, 62–106 |
| Longest of a reload | 322, 360, 360, 438, 438 | 133, 148, 167, 189, 430 |

The 430 ms slice was a warm step, which this does not change; the other four reloads had none over 76 ms. The batches
(`BatchedScenery`, 87–196 ms) and the near ground's first round remain over 100 ms on a busy machine.

A figure's meshes that do not merge (heads, brows, eyes) bake their morphs at the look's weights (`baked-morphs.ts`), as
its merged meshes already did; figures of one look share the baked geometry. Three packed every morph target of each such
geometry, and of each level of detail, into a texture at its first draw: 259 of 574 ms in the longest task of one
profiled Enter World, and none of it since. The longest task from a warmed Enter World through 8 s in the world, five
entries of each page in turn on the GPU machine (WebGL 2, load 6–16, other applications on the GPU): 284, 301, 304, 313,
377 ms before, 203, 206, 216, 219, 222 ms after. What remains of it is mostly the first world frame's `getProgramInfoLog`
waits and its first shadow cascades.

The first world frame no longer links the sun's shadow programs again. The prepare had compiled them with the two
three.js lights the base renderer keeps in its scene; the shadow views draw without lights, and three counts lights into
every program's key, so 15 programs the prepare had built were built once more while the page waited
(render-engine#721). Kits that arrive later are compiled with those lights too (`kitStandIns`), for the main pass. The
longest task from a warmed Enter World through 8 s in the world, five entries of each page in turn without the baked
morphs above (WebGL 2, load 4–6, other applications on the GPU): 294, 294, 298, 320, 324 ms before, 261, 264, 270, 272,
282 ms after. Two programs of the workings' ice still link about 2 s later, 18 and 30 ms of waiting.
With the baked morphs and this together: 174, 177, 180, 199, 206 ms (five entries, load 5–9).

The minimap of the whole zone is made while the character is chosen, in its worker as before; the first world frame
then only shows it, where it used to style the map's vectors and rasterize a coarse one. An entry before it is done
still shows the coarse map. The ambient animals get their culling bounds once per species as they load
(`skin-materials.ts`): each clone skinned all its vertices on the CPU when a frame first tested it. In profiles of a
warmed Enter World the two were about 20 and 18 ms of the first world frame, and are no longer in it. The longest task
did not measurably change (ten entries of each page in turn).

The Enter World times from the baked morphs on are too high: they were taken with the WebGPU flags, under which headless
Chromium composites in software and reads each frame back on the main thread (see "Measuring frame pacing"). That was
113–142 ms of the first world frame in three traces, on both sides of each comparison; a GPU-composited browser does not
pay it. Without those flags (`--angle gl-egl`, `webgpu` off) the longest task of three traced entries was 107, 108 and
148 ms, in each the first world frame: 23–45 ms of it `getProgramInfoLog` waits and about 30 ms waiting for room in the
GPU command and upload buffers.

The kit of moving pieces (`greyhaven-workings`, `KitPieces`) loads in the prebuild's warm step, which waits for it, so
the prebuild's prepare links its programs and uploads its textures. Loaded by the world's first frame, it arrived after
the prepare: one frame linked the ice's two programs and uploaded 15 MB of textures, 28 to 82 ms of GPU calls that now
take 1 ms. The longest task from a warmed Enter World through 8 s in the world, eight entries of each page in turn (WebGL
2, GPU compositing, load 2–4): 62, 64, 68, 80, 87, 90, 94, 123 ms before, 61, 62, 63, 63, 63, 64, 82, 132 ms after; the
two over 100 ms were each page's first entry. All long tasks of an entry together: median 210 ms before, 125 ms after. An
Enter World before the prebuild is done still loads the kit late. From the reload to a prepared picker nothing changed
(seven each: longest 215–227 and 222–234 ms, five to seven tasks over 100 ms), and that is where most tasks over
100 ms are left.

The ambient animals and the batched kits (`KitModules`, `WalkInBuildings`) are built in pieces (`taskPacer`,
`BatchedRoots.inPieces`): a clone or a batch at a time, going on in a new task once 25 ms are spent. A shadow batch takes
a shape's plain float positions and its indices as they are instead of reading each through its accessor. Long tasks from
a reload to the prepared picker, seven reloads of each page in turn (WebGL 2, GPU compositing, load 2–3): all together
2012–2227 ms before (median 2113), 1815–2191 ms after (median 1913); five to eight over 100 ms before, four to six after.
In a trace the two took 141 and 136 ms, each in one task, and no longer show among the tasks over 95 ms. The longest,
218–229 ms before and 222–253 ms after, is the picker's first frame waiting for its programs.

The selection screen prepares its empty stage instead of drawing it while the veil hides it (`WorldView.#emptyStage`).
Drawn, its four programs linked inside that first frame, 215 ms of waiting in a trace. Seven reloads of each page in turn
(WebGL 2, GPU compositing, load 2–3): longest task from a reload to the prepared picker 213–231 ms before (median 224),
139–146 ms after but for one reload's 247 (median 143); the character shows after 1834–2280 ms before (median 2020) and
1622–1946 ms after (median 1834).

The page builds Greyhaven's base scenery in three tasks instead of one (`SceneryBuild`: the base zone's content, its ground
and dressing, its scatter), and loads the fight rules the content is validated against in a task before the catalog
(`loadFightRules`). The scenery stays the one the plain composition gives (a test compares them). Fourteen reloads of
each page in turn, seven with either page first (WebGL 2, GPU compositing, load 2–3): longest task from a reload to the
prepared picker 138–157 ms before (median 142), 108–119 ms after (median 111); three to five over 100 ms before, one to
four after (medians 4 and 2). The world build starts only once the character shows, so that time does not change.

The kits drawn as instanced levels (`InstancedLevels.inPieces`) are built a primitive at a time, the page derives each
kit's placements before the local world reads them (`derivePlacements`), and the prebuild's compose rounds place the first
near ground 25 ms at a time (`Ground.update`'s budget; a tile draws its far level until its near one stands, and a played
frame still places all it is given). An instanced mesh no longer gets an identity matrix per instance it never draws, and
`bentNormals` allocates nothing per triangle. Seven reloads of each page in turn (WebGL 2, GPU compositing, load 2–4):
all long tasks to the prepared picker 1457–1638 ms before (median 1587), 1089–1370 ms after (median 1278); longest
107–120 ms before (median 110), 92–123 ms after (median 105); every reload had one or two tasks over 100 ms before, three
of seven had none after. In a trace the longest left is the physics grid's preparation, 96 ms in one piece. Entering the
world did not change (five entries each, longest 64–124 ms before, 64–99 ms after). Polling `loadingReport()` costs about
106 ms once its log has grown, so a measurement waits for the `vale:prebuild-prepared` mark instead.

A first visit no longer waits on the page's thread for the browser's GPU process. A synchronous WebGL call
(`getContext`, the first `getExtension` of each kind) returns only when that process is through with its work, which on
its cold start took 168–219 ms in one task. `startGpu` (`web/src/world/gpu-start.ts`) lets a worker ask for the browser's
first context, then asks for the page's context and its extensions, each after a fence has shown the process idle. The
static scene's vertices are copied into the module in a task of their own, each dressing file is seeded in its own, no
physics prewarm call follows one that took over 10 ms, and the prewarm compiles the command encoder before the first
world frame needs it. Four fresh browsers with each page in turn, before the GPU start and the single extensions were
added (immediate entry, WebGL 2, GPU compositing, load under 5): 3–4 tasks over 100 ms on a first visit before, 0–2
after; on the reload 0–1 before, none after (longest 95–199 ms before, 81–89 ms after); the character shows on a first
visit after 2417–2544 ms before and 2112–2329 ms after. With the GPU start, measured only on a loaded machine, every
first visit before had the 168–219 ms task and none after. What is left over 100 ms on some first visits is the join's
first hidden frame, the first world frame and the physics grid's preparation.

Enter World's prepare runs the HUD and panels once in a hidden task of their own (`DrawPreparation.only`), and the rounds
that make its figures stop after the unit stage. In traced first visits on a loaded machine (one each, load 18 before and
30 after) the first visible frame took 217 ms (149 ms of CPU) before and 135 ms (122 ms) after, and the HUD's task 84 ms
(58 ms) ahead of it. What is left in that frame is the renderer's first draw of the prepared programs.

The physics prewarm prepares the terrain's grid in steps (`TerrainPreparation`, over physics-engine's
`HeightfieldPreparation`), 32,000 triangles a call, instead of in one call of 96–106 ms on a quiet machine, the longest
idle task of the picker. The prewarm takes 167 calls for Greyhaven, 76 before.

`scripts/profile-browser.py --renderer webgl2` no longer turns Chromium's WebGPU flags on. They composite in software,
which reads every WebGL 2 frame back on the page's thread: in the creator journey, drag frames waited 110–205 ms in
`ReadPixels` with 4–7 ms of CPU, and none did without the flags (`--angle gl-egl`).

On WebGPU the selection figure no longer comes in two tasks. A piece of it unpacks one GLB or makes one body, materials
read their one image instead of unpacking a whole file, and the terrain grid for ground effects is derived only when one
is painted. The world data reaches the WebGPU module in a task per part. Six fresh browsers with each page in turn
(WebGPU, other programs on the GPU, load 27–31): the longest task up to the shown character took 697–794 ms before and
169–254 ms after, and the character showed after 6.2–9.1 s before, with one start of 23.9 s, and 5.2–7.6 s after.

The three.js world view that holds the HUD, the camera and the static scene's data on WebGPU is made behind the character
screen once the worker has handed over its last part, with the minimap; before, all of it was built after the click. It
still downloads no three.js chunk before the character shows. Once the warm-up is done, its hidden frames go on to decode
the buildings around the viewer, a part a frame, which the first world frames did. The first camera searched every
collider for each prop (322 ms of CPU in a traced visit at load 32); it now goes over the colliders once. The world scene
is made in three tasks: the last of its static scene, its placed pieces, and the rest.
Two first visits and two reloads of each page with immediate entry (WebGPU, load 13–27): from the click to the first
world frame 2078–2264 ms on a first visit and 1721–1797 ms on a reload before, 868–928 and 351–432 ms after; Enter World
was enabled after 30.9–31.3 and 29.1–30.2 s before, 32.2–33.4 and 28.4–30.6 s after. Tasks over 100 ms remain in both,
27–34 before and 26–35 after on this loaded machine: textures transcoded whole, the first hidden frame, residents'
figures.

On WebGPU the scenery's textures (`.ktx2`) are decoded with all their levels by the texture worker, as the ground's
already were, and handed over with their file (`provideBundleTexture`); the page's thread transcoded them whole before. A
frame that streams textures in decodes one level of one texture at a time and stops after 8 ms. A figure's body is made
over several frames: each GLB unpacked, then the parse, then the first merge on it (`bundled::put_off`). The world's grass
is a task of its own, and the batcher merges its groups in one and makes its instances in the next. Hand holds and roads
skip what lies outside their bounds before the exact test, with the same results. Two first visits of each page in turn
(WebGPU, immediate entry, other programs on the GPU, load 17–26): all long tasks (50 ms and up) 8.8–9.2 s before and 6.7–8.6 s
after, the longest 364–398 ms before and 232–360 ms after, 33–35 tasks over 100 ms before and 22–30 after; Enter World
was enabled after 31.7–35.7 s before and 31.6–34.3 s after, and the click led to the first frame in 0.8–1.0 s and
0.8–0.9 s.

What the first hidden frame made in one task is made ahead of it, in idle calls (`WorldScene::warm_view`): the static
meshes around the viewer in slices of 8 ms, the near terrain, the grass, the kits' catalogue and the figures' motions.
An imported model decodes an image only when nothing uploaded it before, so the parts of a building no longer transcode
their shared textures again, and the parts only picking tests decode none. The texture worker also makes the levels of
the images buildings and creatures sample (`provideUnitTexture`). A climbing route casts its rays only at the facets its
upright plane crosses, with the same points.
Three first visits and three reloads of each page in turn (WebGPU, immediate entry, load 10–19, other programs on the
GPU): tasks over 100 ms 19–21 on a first visit before and 5–9 after, 7–21 and 4–14 on a reload; all long tasks 5.9–8.1 s
and 2.5–4.3 s on a first visit, 2.9–5.4 s and 2.3–4.8 s on a reload; the longest 196–2375 ms and 160–417 ms on a first
visit, 113–191 ms and 176–199 ms on a reload. Enter World was enabled after 30.9–38.9 s and 24.2–28.3 s on a first visit,
22.4–27.2 s and 22.2–28.3 s on a reload.

A bundle's GLB is written once at its final size instead of being copied three times, and quantized attributes are
converted straight into their bytes. The unpacking of a body took 5.0–5.6 times as long as the decoding of its compressed
views in it before and 3.2 times after (traces, one page each). Greyhaven's dressing collision is parsed once instead of
for its meshes, grips and IDs apart, and with the other large collision files in a task before the content
(`loadCollision`). Whole visits did not differ measurably: three first visits and three reloads of each page in turn
(load 9–19) had 10–23 tasks over 100 ms on a first visit and 1–6 on a reload, against 9–20 and 4–7 before.

The world-build worker ends 20 s after the world's first frame, no longer as the page joins. Giving its heap back held up
whatever the page did at that moment: one trace shows the join's first task waiting 115 of its 154 ms while the worker
shut down. Its memory stays in use that much longer. A figure's meshes are merged with plain arithmetic over flat arrays,
without three's vectors or an array a vertex; the merged buffers are the same, bit for bit.

Work the page did more than once, or in one piece, is gone from the remaining long tasks. The fight rules measure a
weapon's own moves once for each weapon with and without a shield, no longer twice more for every class
(`Rules::class_kit`). A seeded content base validates the terrain once instead of three times
(`ZoneDefinition::with_terrain_of`). A figure's GLB becomes its binary buffer where it is instead of being copied, and its
clips, cloth chain poses and motions are read in frames of their own. A prebuild compose round ends once one kind of
scenery streamed in: static groups for as long as its step lasts, ground tiles likewise, or at most two grass tiles
(`GRASS_TILES_PER_ROUND`).
