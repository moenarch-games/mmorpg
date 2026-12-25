# One load graph for every client: a shared plan with tiers, a tracker and its overlay

Status: accepted (owner direction 2026-12-09, #1810). All three steps are implemented: the plan, the tracker, the overlays and the export (#1810), the entry tier first (#1811) and the programs warmed on the picker (#1812), below, with the native pipeline cache (#1837). Atlas 6.3.i1810 records the decision.

## Context

Owner, 2026-12-09: loading needs "a detailed strategy for how to deal with loading the assets, loading the materials … hide a lot of the loading time … during aspects of the game where we would not need all the things, for example in the character selection screen or the character builder … maybe some debug mode where we see how much we are already preloading … some kind of dependency graph … easier time finding problems, bugs, inefficiencies."

Before this, each path kept its own idea of what it loads: the browser's `RegionArt` listed art pieces per area in TypeScript (the Ranger, `regionModels`, the inn, Outpost kit, settlement props and ambient animals by placement), the WebGPU world asks for bundle files as projections need them (`bundled::wanted`, #1470), the native client builds the zone on a thread at Enter World and uploads its first frame a share per stage frame (#726), and pipelines are warmed by render-engine's `Warmup` (#1758). Nothing said, for all three, what a phase needs, what was loaded when, or what held up the first world frame. `loadingReport()` held marks and counts only.

## Decision

### One plan, in Rust, for all three clients

`mmorpg_presentation::load_graph` (renderer-neutral, WASM-compatible, clients only) derives a DAG from the zone's content and scenery, the selected character's look and the spawn area. Its nodes are typed by an ID prefix:

| Kind | ID | What it stands for |
| --- | --- | --- |
| file | `file:<path>` | a glTF, buffer, texture or bundle file (site path in the browser, bundle path natively) |
| decoded | `decoded:<key>.<variant>` | a glTF entry decoded; needs its files (the bundles' download indexes, `bundled::Art::closures`) |
| upload | `upload:<part>` | a scene part's meshes and textures on the GPU; needs its decoded entries |
| material | `material:<part>` | a scene part's materials |
| pipeline | `pipeline:<family>` | the static, batched, skinned, terrain, water or grass pipeline family warmed |
| part | `part:<name>` | a scene part: the figure (`Ranger`), the selected look (`viewer`), a creature, the residents, a kit, the terrain, grass, water, static scenery |
| area | `area:<id>` | a named area: complete once all its parts are |
| derived | `derived:<work>` | work derived on the client: content seed, scenery build, terrain tiles, static scene, far terrain, grass seed, world build, physics prewarm; natively the nature and ground libraries, the composed first view and its upload; the WebGPU warm-up |

Each node has a **tier**: **T0** the picker (the figure and the selected look), **T1** entry (the derived work and static world the first frame needs, the spawn area's inn, which alone holds Enter World (#395), with their materials and pipelines), **T2** the spawn area complete, **T3** the areas within the streaming radius (60 m) of it, **T4** the rest. A node needed by several is listed once, at the earliest tier any dependent needs it in, and its dependencies are pulled to that tier too; nodes are ordered by tier and then after what they need. The plan is a pure function of its inputs (unit-tested: the Outpost spawn's T0–T1 holds the viewer's closure, the inn and their materials and pipelines; no node twice). The clients differ only in the derived work they do; each names the client (`webgl2`, `webgpu`, `native`).

The browser's per-area art pieces now come from the plan (`areaPieces`, the same order as before, proved equal to the page's former derivation by a test), so `RegionArt` keeps no second list. `regionModels` reads the same shared derivation.

### A tracker that observes

`LoadTracker` keeps each node's state (planned → queued → fetching → decoded → uploaded → warmed, or failed), bytes, first report and completion times, and the phase (boot, title, picker, creator, entering, world) each happened in. A load the plan does not list is kept as **unplanned**; it is a **finding** when it is a part, pipeline or derived work, or a file under a directory whose files the plan lists, since then the plan should have predicted it. At the first world frame it keeps **what blocked it**: the loads busy between Enter World and that frame, longest first, and the T0/T1 nodes still not done. A new selection replans and keeps every report.

The existing loaders report into it without changing their order or timing:

- **Browser** (`web/src/load-graph/`): every same-origin fetch through a `PerformanceObserver` (after the fact; loaders are untouched), `RegionArt`'s pieces, placed kits, the static scene's parts, the Wasm runtime's derived work, the WebGPU warm-up, and each three.js program compiled, by family. Recording only appends to a page-side log; the Wasm tracker applies it when the overlay or `loadingReport()` asks, and replays it if the backend turns out to be the other one.
- **Native** (`mmorpg_client::load_graph`): `prepare_zone`'s steps, each bundle file's first read (with its bundle's closures), the pipeline warm-up, the first frame's upload, and the phases.

### Overlay and export

Both clients show the same summary: the graph by tier coloured by state with totals (nodes, bytes, span, the phase it completed in), the pending loads, the findings, what blocked the first frame, and a timeline of the longest loads with the phase changes. The browser shows it with `?loading` and F2; the native client with F2 or `MMORPG_LOAD_OVERLAY=1`. Shift+F2 saves the JSON export (`mmorpg-load-graph-v1`: summary, every node with its dependencies and track, every state change up to 8 192); natively also `MMORPG_LOAD_REPORT=<path>` at the first world frame. `loadingReport().loadGraph` carries the browser's, and `scripts/profile-browser.py` stores it.

### What it does not do yet

This step changes what is tracked and shown, not what loads when. For #1811 (owner decision 2026-12-09): **Enter World waits only for T1**; the scheduler works T1 → T2 → T3 through the plan in idle time during the title, picker and creator, with per-frame budgets as data, and T2+ stream in behind fog and a fade-in, never a stand-in. For #1812: the plan lists every program and pipeline variant a tier needs and the overlay shows which compiled late. The plan's gaps are recorded as such: the WebGPU path reports files, derived work and phases but not its unit parts or pipelines, the native plan does not know the selected look's entries, and the browser knows file closures only for the figure and equipment releases.


### Step 2: the entry tier first (#1811)

- **What T1 holds.** A placed kit belongs to the entry tier when one of its placements stands within 50 m of the spawn area's ground (`ZoneArt::place_kits`), to T3 when near a neighbouring area, and to T4 otherwise. In the browser that ground is the area's rectangle in the scenery export: the ground it was designed round, not its larger traced outline. The page requests the same list it waits for (`entryKits`, #1972). T1 is the figure and look, the derived work and static world the first frame needs, the spawn area's inn and these kits.
- **Enter World waits for T1 only.** The browser (WebGL 2) enables Enter World once the inn and the entry kits (`entryKits`) have settled. Before, it waited for the inn alone, and the kits around the spawn arrived after entry. The spawn area's creatures, residents and other kits (T2) and the neighbours (T3) keep loading in idle time during the picker and stream in after entry, as before. Kits and buildings fade in, and nothing stands in for a unit (Atlas 6.2.i1470). The WebGPU world keeps its own entry: its essential bundles, then the warm-up (6.3.i1455, 6.3.i1470).
- **The native client prepares on the stage.** It builds the zone's scenery, static world and nature and ground libraries off the window thread from the moment the selection stage shows. Before, it did so from Enter World on. It composes the first view only once Enter World names the look and the zone's first projection has arrived.
- **Budgets as data.** `LOAD_BUDGETS` holds today's values: background pieces in flight (1), the entry-kit padding (50 m) and the native upload share per stage frame (8 ms). The browser's `ArtPrefetch` and the native stage read them from there.
- **Left with their own issues:** building the terrain tiles once for both Wasm modules is #1807. The WebGPU path's unit art and pipelines are not reported to the graph yet. All the WebGL 2 programs still compile on the first world frame, which #1812 covers.

### Step 3: every program the entry draws, warmed on the picker (#1812)

- **Programs by family.** The browser classifies each three.js program by the defines in its vertex shader: `USE_SKINNING` is skinned, `USE_BATCHING` or `USE_INSTANCING` is batched, and the rest go by name (grass, water, terrain) or count as static. Before, every program counted as static. The export lists every program created, with its features and the phase it was created in. `scripts/check-load-graph.py` reports and limits the ones created between Enter World and the first world frame.
- **The entry's figures are warmed on the picker.** The local host's expected entry is a throwaway projection: what the selected character sees on joining, which the WebGPU world already warms with (6.3.i1455). The prebuild presents it through a throwaway unit presenter and creates its figures (residents, creatures, the viewer) hidden, through the world's own imported-model path. It then compiles them in the world's lighting passes together with the world's roots. The figures are drawn nowhere. They stay until 15 s after the world's first frame, so their programs stay alive until the world's own units hold them. Before, Enter World's prepare compiled about 35 skinned programs while the selection screen waited.
- **The native pipeline cache (#1837).** render-engine passes a `wgpu::PipelineCache` to every pipeline it creates (render-engine#391). The native client keeps one cache file per Vulkan adapter, driver and wgpu version in its cache directory (`wgpu::util::pipeline_cache_key`). It writes the file atomically after the warm-up and on exit. A missing, truncated or foreign file starts an empty cache, and other backends run without one. With the driver's own disk cache off, the debug client's warm-up took 6.8–6.9 s without the cache and 1.86–1.89 s from it on later launches.

## Consequences

- One owner of what each phase needs (DESIGN-006); a scheduler can be written over it without a fourth list.
- Per-frame cost: one length check of the program list and, while the overlay shows, at most four summaries a second over every node (`load-graph-tracking` in `.performance/contract.json`). The browser's log is bounded (60 000 entries), the tracker's state-change timeline too.
- Findings are only as good as the plan's coverage; a gap shows as unplanned loads, which is the point.
