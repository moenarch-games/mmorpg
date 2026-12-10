# One load graph for every client: a shared plan with tiers, a tracker and its overlay

Status: accepted (owner direction 2026-12-09, #1810). Step 1 of 3 is implemented: the plan, the tracker, the overlays and the export. Step 2 (#1811) schedules loading over the plan; step 3 (#1812) completes its pipeline coverage. Atlas 6.3.i1810 records the decision.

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

## Consequences

- One owner of what each phase needs (DESIGN-006); a scheduler can be written over it without a fourth list.
- Per-frame cost: one length check of the program list and, while the overlay shows, at most four summaries a second over every node (`load-graph-tracking` in `.performance/contract.json`). The browser's log is bounded (60 000 entries), the tracker's state-change timeline too.
- Findings are only as good as the plan's coverage; a gap shows as unplanned loads, which is the point.
