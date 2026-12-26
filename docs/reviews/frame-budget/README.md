# Frame budget: where the milliseconds go

Question (owner): can we save a lot of milliseconds per frame with lower-polygon models?

**Short answer: yes, but mostly not in the camera view, and not first.**

- On `high` at 1080p, the native GPU frame is 12–26 ms across six poses. One LOD level coarser
  everywhere saves 3.7–13.8 ms of it. More than half of that saving (31–74 % per pose) lands
  in the **water reflection pass**, which redraws the full-detail scene once per mirror plane.
  The rest is the lit opaque pass (1.7–3.7 ms) and shadows (0.7–1.4 ms).
- The same coarser level is visibly worse in the camera view: a tree's L2 is a smooth shell, not
  leaf cards (`woods-base-vs-lod-plus1.jpg`: top as shipped, bottom one level coarser). So the polygons worth cutting are the ones
  drawn into **reflections and shadows**, where it does not show, plus a missing intermediate
  tree level.
- The cheapest win is not polygons at all: render-engine #290 (already merged upstream, not yet
  in mmorpg's lock) skips and scissors the reflection passes and saves 2.7–6.1 ms in five of six
  poses with identical frames.
- Lit opaque and reflections are mostly fragment-bound (61–83 % of their cost scales with
  pixels); shadows are entirely geometry/draw-bound. Natively the frame is not draw-call bound;
  the WebGL 2 browser frame is CPU-bound (15–30 ms CPU per frame).

## Ranked recommendations

Expected savings are GPU ms per frame on this machine at 1080p `high`, measured unless marked
*estimate*. "After #290" means measured on main with render-engine #290 applied.

| # | Change | Kind | Assets / pass | Expected saving | Effort |
| --- | --- | --- | --- | --- | --- |
| 1 | **Adopt render-engine #290** (reflection passes skipped when water is under 0.1 % of the frame or barely reflective, scissored to the water otherwise) | fragment | water reflection | **measured** ruins-arch 2.7, ruins-glade 6.1, ruins-night 5.5, woods 4.0, hub 2.9, stillwater-night 0.1 ms; wall frame −1.3 to −7.2 ms; frames byte-identical (#290's test) | small: `cargo update -p render-engine`; the lock also moves 7 other commits, which add fields mmorpg's struct literals must fill (`Instance::appearance`, #277; material `wind` and `back_face_normals`, #273, #278) |
| 2 | **Reflection LOD**: nature draws one level coarser in reflection views | polygons (+ leaf overdraw) | tree.conifer, tree.broadleaf (L1 2,700 → L2 ~750 tris in the mirror); water reflection | **measured after #290** (reflection pass, +1 level vs none): woods 6.2, stillwater-night 5.4, ruins-glade 1.4, hub 0.7, ruins-arch/-night ≈0 ms | medium: render-engine needs per-instance reflection proxies (as `ShadowCasting::proxies` gives sun cascades); mmorpg then sets them in `NatureGpu::instances` |
| 3 | **Nature shadow proxies**: settled trees, bushes and rocks cast a coarser level (L2 shells in cascades 1–3, L1 in cascade 0) | polygons | trees: 37–65 % of shadow triangles; shadow passes | **measured** with the coarsest level: 0.7–1.2 ms; *estimate* with L2 shells: 0.6–1.0 ms | small, mmorpg only: `ShadowCasting::proxies` already exists (`graphics/frame.rs`, units use it) |
| 4 | **Intermediate tree level**: a leaf-card level at ~1,000 tris between L1 (2,700, cards) and L2 (720–785, shell); then hand L1 over at ~0.12 screen size instead of 0.05 | polygons (+ leaf overdraw) | tree.conifer, tree.broadleaf; lit opaque (and #2, #3 inherit it) | *estimate* about half of experiment (a)'s lit-opaque saving: 1–2 ms (full level coarser: 1.7–3.7 ms) | medium: asset-tooling level + `nature::TREE_MIN_SCREEN_SIZES` |
| 5 | **Humanoid figure LOD** for distant units (camera and reflection) | polygons | `unit-npc-*` figures, 29–46k tris each, no LOD outside shadows; ruins-glade sees 65 of them: 675k camera + 706k reflection tris | *estimate* from each pass's fixed (per-triangle) cost: ruins-glade ≈1.0 ms, hub ≈0.6 ms | small–medium: the runtime simplification `shadow::unit_proxies` already makes 30 % / 10 % index levels |
| 6 | **Shadow proxy or LOD for the Outpost settlement** | polygons | `greyhaven.fort.settlement`: one 92,988-tri placement (16 primitives), no LOD, in all four cascades (310–342k shadow tris) and reflections | *estimate* ≈0.3 ms where visible; **done** (#1742, [fort LOD](../fort-lod/README.md)): 0.3–0.5 ms on high at the Outpost | small: simplified proxy through the same mechanism |
| 7 | **Do not draw underground shrine geometry from above** | polygons / draws | `shrine.kit.cave-tunnel`: 14 × 6,528 tris drawn in 4 of 6 poses, cast into shadows (98–150k) and reflections (65–183k) | *estimate* ≈0.2 ms | small: cull or `casts: false` while the eye is outside |
| 8 | Reflection resolution on `high` (half → ~0.35 scale) | fragment | water reflection, 75–83 % per-pixel | **measured** `medium`'s reflections (quarter scale, one plane, before #290): 2.3–9.4 ms; a smaller step keeps more quality | trivial, but a visual decision for the owner |

Not worth doing on this evidence:

- Raising the shadow caster cut-off (2 → 8 texels): −17 to −32 % shadow draws, **0.0–0.1 ms**.
- Instancing or merging for the native client: its CPU work per frame (presentation, instance
  resolution, prepare, encode) is 3.3–5.4 ms against a 12–26 ms GPU frame, and cutting shadow
  draws by a third changed no GPU time. Revisit draw count for the **browser** (below), where it
  does bind.
- Particles (≤0.9 ms, Stillwater mist at night), bloom (0.19 ms), tone map (0.05 ms), sky
  (0.6 ms): small.

## Follow-up: recommendations 3, 5, 6 and 7 without a visible change (#1709)

Same harness and poses on main `c68c3fbf`, each change alone against all four off, two rounds,
medians, GPU ms saved (— none beyond noise); the camera view compared pixel by pixel with the
same frame off.

| Change | ruins-arch | ruins-glade | ruins-night | woods | stillwater-night | hub |
| --- | --- | --- | --- | --- | --- | --- |
| 3: nature casts its first level into the two far cascades | 0.04 | 0.16 | — | 0.02 | — | 0.03 |
| 5: distant figures draw their shadow levels (camera and reflections) | 0.06 | 0.15 | — | — | — | — |
| 7: the shrine's cave past its first cells, unseen from outside | 0.03 | — | 0.02 | 0.05 | — | 0.08 |
| all three (GPU ms saved, of 12–25) | 0.05 | **0.34** | 0.00 | 0.10 | 0.00 | **0.17** |

- **3** saves 0.5–0.9 ms (shadow pass) with the second level's canopy shells in the far
  cascades, as recommended, but the shell without leaf cards visibly changes distant canopies'
  self-shadowing at sunset (ruins-arch: 0.8 % of pixels off by more than 8 levels even with the
  farthest cascade alone) and ground shadows under mid-distance trees. Kept to the first level,
  leaf cards and all.
- **5** draws a figure's 30 % and 10 % levels only where their error stays under a quarter pixel
  (from about 47 m and 186 m at 1080p); half a pixel saved 0.26 ms at ruins-glade but shifted the
  shading of a skirt at 20 m. ruins-glade's camera triangles fall 2.65M → 2.18M.
- **6** needs an authored proxy: the settlement is assembled from closed pieces (logs, planks,
  boxes), and meshoptimizer removes none of its 92,988 triangles even at a 1 m error (pruning
  about 7 % at 15 cm), so no runtime proxy stays within a shadow texel. Not changed.
- Proxied nature instances are culled one by one rather than by grid cell: render-engine's CPU
  `prepare` does about 15,000 more bounds tests per frame where trees cast, 0.0–0.6 ms on this
  shared machine.

## Follow-up: recommendation 5 with the authored levels (#1735)

Dressed figures now draw asset-tooling #995's body and garment levels (lod1–lod3, switched as a
whole by the body's `lodChain`; 12 / 28 / 56 m at the policy's reference) and cast lod2 and their
coarsest into the sun cascades, instead of #1709's runtime levels. One GPU process per preset
(`MMORPG_PROFILE_VARIANTS='before:figlods=off;after:'`, the frame before as `@before`), RTX 3060
Ti, 1920×1080, 120 frames, medians; triangles are camera plus reflections, then shadows.

| Preset, pose | camera + reflection tris | shadow tris | GPU ms |
| --- | --- | --- | --- |
| high, crowd | 2.31M → 1.64M | 3.16M → 2.93M | 8.43 → 8.07 |
| high, hub | 2.10M → 1.99M | 3.83M → 3.65M | 12.38 → 12.18 |
| high, ruins-glade | 2.24M → 2.15M | 2.83M → 2.80M | 20.12 → 20.09 |
| medium, crowd | 2.26M → 1.54M | 1.62M → 1.45M | 7.47 → 7.09 |
| medium, hub | 1.65M → 1.52M | 1.97M → 1.80M | 8.98 → 8.77 |
| medium, ruins-glade | 1.88M → 1.78M | 1.79M → 1.77M | 15.97 → 16.01 |

ruins-glade's figures mostly stood beyond #1709's quarter-pixel distances already; the crowd's
nearer rows gain most. asset-tooling #1002 moves the switches to about 5 / 10 / 20 m (and adds a
lod4 and an impostor) in the descriptors alone. `figure_lod_shots` draws the Ranger, the Warden
in plate and a farmer near, just past the first switch and past the last, at their levels and at
lod0: the pairs match.

## Setup

- `main` at `158c384d` (with #1703: bloom on medium/high, sun inscattering, ambient life,
  tiered nature LODs per preset); render-engine `7283671` as locked. render-engine #290 is
  measured separately (`re290`): `7283671` with only #290 cherry-picked.
- Native `outpost_frame_time` (release), RTX 3060 Ti, Vulkan, driver 595.112.07, 1920×1080,
  `MMORPG_PROFILE_QUALITY=high` (render scale 1, shadows `high`, no degradations), 120 frames
  per pose, statistics over frames 31–120, GPU time per pass from timestamp queries. Every run
  held the machine's single GPU lock.
- Effects on: four sun cascades (nearest every frame, the far ones alternating, so three of
  four per frame), local water reflections (half size, two planes, every frame), bloom, GPU
  particles with ambient life, physical sky with inscattering, clustered lights, TonyMcMapface.
  **Off on `high`: SSAO** (`ambientOcclusion: off` in `content/settings/graphics-quality.json`).
- Poses, each at its review hour (`scripts/review-poses.json`):

| Pose | Eye → target | Hour |
| --- | --- | --- |
| ruins-arch | (-76.5, 12.7, 47.7) → (-92, 13, 47.6) | 17.6 |
| ruins-glade | (-100.5, 14.2, 55.2) → (-84, 11.6, 44.5) | 12.5 |
| ruins-night | (-84, 13, 51) → (-99, 12, 46) | 23 |
| woods (dense woods, the `woods` debug view) | (-41, 18, 16) → (-69, 14, 0) | 10 |
| stillwater-night (the `stillwater-lake` pose) | (-56, 33, -39) → (-87, 11, -53) | 22 |
| hub (Outpost town hub, the `hub` debug view) | (5, 8.5, 31) → (-14, 3, 4) | 10 |

- Experiments, all else fixed; each a **local, uncommitted** debug switch (diffs kept outside
  the repository, none ships here):
  - (a) `lod-plus1`: every LOD-chained placement one level coarser than the picker chose;
  - (b) `lod-coarsest`: every LOD-chained placement at its coarsest level;
  - (c1) `shadow-coarsest`: settled nature placements cast their coarsest level;
  - (c2) `caster-texels8`: smallest sun-shadow caster 2 → 8 texels (shorter caster cut-off);
  - `reflections-medium` / `reflections-off`: water reflections at `medium`'s setting or off;
  - `base-540p`: the baseline at 960×540, same LOD choice (it does not depend on pixel height),
    a quarter of the pixels: splits each pass into fixed and per-pixel cost;
  - `re290`, `re290-lod-plus1`: with render-engine #290, alone and with (a).
- Triangles and draws come from a local render-engine counter of every CPU draw by view and
  mesh (render-engine's own `PrepareWork` only sums shadow and reflection views together).

## Noise

The baseline and every experiment ran three times; medians are reported. Uncontended runs
repeated within 1 % (GPU total). The first three baseline rounds overlapped other GPU and CPU
work on the shared machine and spread by 37–59 % (`base-early` in the JSON). They were replaced
by three later rounds (4–6) that agree with each other and with the experiments that leave the
baseline untouched (`caster-texels8`). A few experiment rounds caught one contended view
(spreads of 12–184 % in the noise table below); medians are unaffected. Wall frame times on
this harness include waiting for the GPU each frame and vary more than GPU time.

### Fixed versus per-pixel cost (1080p against 540p)

The same poses at a quarter of the pixels with identical geometry. With cost = fixed +
per-pixel × pixels, the fixed part is geometry, vertex work and draws, the per-pixel part
shading, overdraw and alpha testing.

| Pose | pass | 1080p | 540p | fixed (geometry, draws) | per-pixel | per-pixel share |
| --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | water reflection | 2.87 | 1.08 | 0.49 | 2.38 | 83 % |
| ruins-arch | lit opaque | 7.96 | 3.49 | 2.01 | 5.95 | 75 % |
| ruins-arch | shadow | 2.52 | 2.51 | 2.51 | 0.01 | 0 % |
| ruins-glade | water reflection | 9.72 | 4.24 | 2.41 | 7.31 | 75 % |
| ruins-glade | lit opaque | 8.99 | 3.90 | 2.21 | 6.78 | 75 % |
| ruins-glade | shadow | 2.58 | 2.57 | 2.57 | 0.01 | 0 % |
| ruins-night | water reflection | 5.61 | 2.14 | 0.98 | 4.63 | 83 % |
| ruins-night | lit opaque | 5.46 | 2.51 | 1.52 | 3.94 | 72 % |
| woods | water reflection | 13.22 | 5.10 | 2.39 | 10.83 | 82 % |
| woods | lit opaque | 8.53 | 4.22 | 2.79 | 5.75 | 67 % |
| woods | shadow | 2.63 | 2.61 | 2.60 | 0.02 | 1 % |
| stillwater-night | water reflection | 7.14 | 2.90 | 1.49 | 5.64 | 79 % |
| stillwater-night | lit opaque | 4.67 | 1.88 | 0.96 | 3.72 | 80 % |
| hub | water reflection | 5.54 | 3.02 | 2.18 | 3.36 | 61 % |
| hub | lit opaque | 5.46 | 2.72 | 1.81 | 3.65 | 67 % |
| hub | shadow | 1.83 | 1.82 | 1.82 | 0.01 | 1 % |

| Pose | GPU total 1080p | GPU total 540p |
| --- | --- | --- |
| ruins-arch | 14.35 | 7.77 |
| ruins-glade | 22.25 | 11.42 |
| ruins-night | 12.10 | 5.37 |
| woods | 25.58 | 12.73 |
| stillwater-night | 13.97 | 5.84 |
| hub | 13.84 | 8.28 |

Shadows do not scale with the frame (their maps are fixed), so all their cost is geometry and
draws, and triangle cuts translate there directly. Experiment (a) cut more reflection and
lit-opaque time than those passes' fixed parts: coarser tree levels also have fewer
alpha-tested leaf cards, so they save overdraw as well as vertices.

### With render-engine #290 (measured, three rounds each)

| Pose | GPU main | GPU + #290 | saved | reflection | + #290 and (a) | saved vs main | reflection | wall frame main → #290 → #290+(a) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 14.35 | 11.63 | **2.72** | 2.87 → 0.14 | 7.13 | **7.22** | 0.12 | 19.0 → 15.9 → 11.2 |
| ruins-glade | 22.25 | 16.15 | **6.10** | 9.72 → 3.62 | 11.30 | **10.95** | 2.23 | 28.9 → 22.2 → 17.0 |
| ruins-night | 12.10 | 6.64 | **5.46** | 5.61 → 0.16 | 4.53 | **7.57** | 0.13 | 17.6 → 10.4 → 8.1 |
| woods | 25.58 | 21.55 | **4.03** | 13.22 → 9.18 | 10.69 | **14.89** | 3.00 | 33.0 → 26.6 → 15.5 |
| stillwater-night | 13.97 | 13.86 | **0.11** | 7.14 → 7.05 | 6.50 | **7.47** | 1.62 | 19.0 → 17.7 → 10.2 |
| hub | 13.84 | 10.95 | **2.89** | 5.54 → 2.64 | 7.85 | **5.99** | 1.91 | 21.1 → 16.4 → 13.1 |

With #290 the remaining reflection cost is where water fills much of the frame (woods' brook and
lake, Stillwater); coarser nature in the mirror removes most of it there (recommendation 2).

## Top 10 assets per pose

From one dump of the baseline's last frames per pose. Triangles are index count / 3 × instances
submitted on the CPU; "instances" counts drawn instances (a multi-primitive model counts once per
primitive). LOD levels are the `high` preset's tiered chain (#1703). The hand-over column shows
where each level hands over to the next (projected bounding-sphere diameter at 1080p) and how
many times more triangles it has there than a budget of about one front-facing triangle per
10 px² (a generous budget for foliage). Skinned figures and the `scenery` meshes (terrain
chunks, the far ring, the lake bed, paths) have **no LOD chain**; nor do
`greyhaven.fort.settlement` and `shrine.kit.cave-tunnel` (single level).

#### ruins-arch

| # | Asset (camera) | camera tris | instances | levels drawn | LOD chain (tris per level) | hand-over size, over-detail there | shadow tris | reflection tris |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | greyhaven.nature.tree.conifer | 731k | 1467 | L0×23, L1×589, L2×333, L3×98, L4×424 | 7,115 / 2,690 / 720 / 272 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 23px ×8.7, L3 16px ×6.9 | 1,949k | 846k |
| 2 | greyhaven.nature.tree.broadleaf | 250k | 558 | L0×18, L1×169, L2×118, L3×38, L4×215 | 7,217 / 2,708 / 785 / 317 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 24px ×8.9, L3 17px ×7.4 | 881k | 210k |
| 3 | scenery terrain (ground-grass-far) | 174k | 19 | — | none | — | 141k | 240k |
| 4 | scenery all-lake-bed | 35k | 4 | — | none | — | 140k | 70k |
| 5 | greyhaven-meadow.kit.grass-short | 34k | 204 | L0×204 | 168 / 62 | L0 55px ×0.4 | 102k | 0k |
| 6 | greyhaven-meadow.kit.grass-tall | 34k | 148 | L0×148 | 228 / 52 | L0 55px ×0.5 | 96k | 0k |
| 7 | scenery all-far | 31k | 1 | — | none | — | 123k | 61k |
| 8 | greyhaven-meadow.kit.grass-clump | 30k | 260 | L0×260 | 116 / 24 | L0 36px ×0.6 | 94k | 0k |
| 9 | scenery terrain (ground-grass) | 17k | 5 | — | none | — | 60k | 23k |
| 10 | animal figures (skinned, no LOD) | 16k | 58 | — | none | — | 39k | 17k |

Shadow passes (all cascades, 4.34M): greyhaven.nature.tree.conifer 1,949k, greyhaven.nature.tree.broadleaf 881k, scenery terrain (ground-grass-far) 141k, scenery all-lake-bed 140k, scenery all-far 123k, greyhaven-meadow.kit.grass-short 102k, greyhaven-meadow.kit.grass-tall 96k, greyhaven-meadow.kit.grass-clump 94k, scenery terrain (extra-path) 77k, greyhaven.nature.bush.1 60k

#### ruins-glade

| # | Asset (camera) | camera tris | instances | levels drawn | LOD chain (tris per level) | hand-over size, over-detail there | shadow tris | reflection tris |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | humanoid figures (skinned, no LOD) | 675k | 300 | — | none | — | 0k | 706k |
| 2 | greyhaven.nature.tree.broadleaf | 409k | 514 | L0×62, L1×229, L2×136, L4×87 | 7,217 / 2,708 / 785 / 317 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 24px ×8.9, L3 17px ×7.4 | 1,303k | 696k |
| 3 | greyhaven.nature.tree.conifer | 289k | 507 | L0×41, L1×174, L2×76, L3×2, L4×214 | 7,115 / 2,690 / 720 / 272 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 23px ×8.7, L3 16px ×6.9 | 1,352k | 492k |
| 4 | scenery terrain (ground-grass-far) | 181k | 18 | — | none | — | 0k | 333k |
| 5 | greyhaven.fort.settlement | 93k | 16 | L0×16 | none (92,988 single level) | — | 310k | 172k |
| 6 | scenery terrain (extra-path) | 50k | 4 | — | none | — | 151k | 101k |
| 7 | river-stones.kit.bank-1 | 45k | 45 | L0×25, L1×20 | 1,400 / 490 / 135 | L0 67px ×2.0, L1 22px ×6.2 | 118k | 47k |
| 8 | scenery all-lake-bed | 35k | 4 | — | none | — | 140k | 0k |
| 9 | other skinned figures | 31k | 126 | — | none | — | 0k | 0k |
| 10 | scenery all-far | 31k | 1 | — | none | — | 123k | 61k |

Shadow passes (all cascades, 6.38M): greyhaven.nature.tree.conifer 1,352k, greyhaven.nature.tree.broadleaf 1,303k, greyhaven.fort.settlement 310k, greyhaven-meadow.kit.grass-short 161k, scenery terrain (extra-path) 151k, greyhaven-meadow.kit.grass-tall 150k, greyhaven-meadow.kit.grass-clump 147k, scenery all-lake-bed 140k, unit shadow proxies 132k, scenery all-far 123k

#### ruins-night

| # | Asset (camera) | camera tris | instances | levels drawn | LOD chain (tris per level) | hand-over size, over-detail there | shadow tris | reflection tris |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | greyhaven.nature.tree.conifer | 851k | 1524 | L0×20, L1×705, L2×404, L3×88, L4×307 | 7,115 / 2,690 / 720 / 272 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 23px ×8.7, L3 16px ×6.9 | 0k | 1,458k |
| 2 | greyhaven.nature.tree.broadleaf | 266k | 534 | L0×9, L1×204, L2×138, L3×25, L4×158 | 7,217 / 2,708 / 785 / 317 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 24px ×8.9, L3 17px ×7.4 | 0k | 379k |
| 3 | scenery terrain (ground-grass-far) | 162k | 15 | — | none | — | 0k | 250k |
| 4 | scenery all-lake-bed | 35k | 4 | — | none | — | 0k | 70k |
| 5 | scenery all-far | 31k | 1 | — | none | — | 0k | 61k |
| 6 | greyhaven-meadow.kit.grass-short | 26k | 152 | L0×152 | 168 / 62 | L0 55px ×0.4 | 0k | 0k |
| 7 | greyhaven-meadow.kit.grass-tall | 21k | 94 | L0×94 | 228 / 52 | L0 55px ×0.5 | 0k | 0k |
| 8 | greyhaven-meadow.kit.grass-clump | 21k | 180 | L0×180 | 116 / 24 | L0 36px ×0.6 | 0k | 0k |
| 9 | scenery terrain (ground-grass) | 20k | 6 | — | none | — | 0k | 28k |
| 10 | shrine.kit.cave-tunnel | 20k | 3 | L0×3 | none (6,528 single level) | — | 0k | 0k |

#### woods

| # | Asset (camera) | camera tris | instances | levels drawn | LOD chain (tris per level) | hand-over size, over-detail there | shadow tris | reflection tris |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | greyhaven.nature.tree.conifer | 1,041k | 1600 | L0×12, L1×998, L2×275, L3×80, L4×235 | 7,115 / 2,690 / 720 / 272 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 23px ×8.7, L3 16px ×6.9 | 1,768k | 1,882k |
| 2 | greyhaven.nature.tree.broadleaf | 539k | 763 | L0×20, L1×495, L2×102, L3×28, L4×118 | 7,217 / 2,708 / 785 / 317 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 24px ×8.9, L3 17px ×7.4 | 1,276k | 898k |
| 3 | scenery terrain (ground-grass-far) | 150k | 18 | — | none | — | 0k | 258k |
| 4 | shrine.kit.cave-tunnel | 91k | 14 | L0×14 | none (6,528 single level) | — | 150k | 65k |
| 5 | greyhaven.fort.settlement | 71k | 5 | L0×5 | none (92,988 single level) | — | 340k | 71k |
| 6 | river-stones.kit.bank-1 | 49k | 51 | L0×26, L1×25 | 1,400 / 490 / 135 | L0 67px ×2.0, L1 22px ×6.2 | 163k | 36k |
| 7 | river-stones.kit.bank-2 | 38k | 61 | L0×33, L1×28 | 900 / 314 / 86 | L0 45px ×2.8, L1 15px ×8.7 | 129k | 0k |
| 8 | scenery all-lake-bed | 35k | 4 | — | none | — | 140k | 35k |
| 9 | humanoid figures (skinned, no LOD) | 35k | 15 | — | none | — | 0k | 0k |
| 10 | scenery terrain (extra-path) | 33k | 3 | — | none | — | 163k | 55k |

Shadow passes (all cascades, 6.27M): greyhaven.nature.tree.conifer 1,768k, greyhaven.nature.tree.broadleaf 1,276k, greyhaven.fort.settlement 340k, river-stones.kit.bank-1 163k, scenery terrain (extra-path) 163k, shrine.kit.cave-tunnel 150k, scenery all-lake-bed 140k, river-stones.kit.bank-2 129k, scenery all-far 123k, unit shadow proxies 113k

#### stillwater-night

| # | Asset (camera) | camera tris | instances | levels drawn | LOD chain (tris per level) | hand-over size, over-detail there | shadow tris | reflection tris |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | greyhaven.nature.tree.conifer | 319k | 336 | L0×12, L1×324 | 7,115 / 2,690 / 720 / 272 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 23px ×8.7, L3 16px ×6.9 | 0k | 843k |
| 2 | greyhaven.nature.tree.broadleaf | 276k | 286 | L0×9, L1×277 | 7,217 / 2,708 / 785 / 317 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 24px ×8.9, L3 17px ×7.4 | 0k | 412k |
| 3 | shrine.kit.cave-tunnel | 91k | 14 | L0×14 | none (6,528 single level) | — | 0k | 0k |
| 4 | scenery terrain (ground-grass-far) | 75k | 8 | — | none | — | 0k | 77k |
| 5 | greyhaven.fort.settlement | 55k | 2 | L0×2 | none (92,988 single level) | — | 0k | 55k |
| 6 | crag.kit.outcrop-talus-2 | 49k | 24 | L0×18, L1×6 | 2,499 / 708 / 192 | L0 117px ×1.2, L1 39px ×3.0 | 0k | 50k |
| 7 | scenery all-lake-bed | 35k | 4 | — | none | — | 0k | 0k |
| 8 | scenery all-far | 31k | 1 | — | none | — | 0k | 31k |
| 9 | river-stones.kit.bank-2 | 30k | 43 | L0×28, L1×15 | 900 / 314 / 86 | L0 45px ×2.8, L1 15px ×8.7 | 0k | 0k |
| 10 | river-stones.kit.bank-1 | 26k | 28 | L0×13, L1×15 | 1,400 / 490 / 135 | L0 67px ×2.0, L1 22px ×6.2 | 0k | 15k |

#### hub

| # | Asset (camera) | camera tris | instances | levels drawn | LOD chain (tris per level) | hand-over size, over-detail there | shadow tris | reflection tris |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | greyhaven.nature.tree.conifer | 790k | 1224 | L1×759, L2×263, L3×70, L4×132 | 7,115 / 2,690 / 720 / 272 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 23px ×8.7, L3 16px ×6.9 | 1,167k | 1,622k |
| 2 | greyhaven.nature.tree.broadleaf | 421k | 597 | L1×430, L2×70, L3×26, L4×71 | 7,217 / 2,708 / 785 / 317 / 16 | L0 378px ×0.3, L1 54px ×5.9, L2 24px ×8.9, L3 17px ×7.4 | 842k | 859k |
| 3 | humanoid figures (skinned, no LOD) | 288k | 116 | — | none | — | 109k | 645k |
| 4 | scenery terrain (ground-grass-far) | 125k | 15 | — | none | — | 0k | 244k |
| 5 | greyhaven.fort.settlement | 93k | 13 | L0×13 | none (92,988 single level) | — | 342k | 185k |
| 6 | shrine.kit.cave-tunnel | 91k | 14 | L0×14 | none (6,528 single level) | — | 98k | 183k |
| 7 | scenery terrain (extra-path) | 37k | 5 | — | none | — | 197k | 73k |
| 8 | climbing.kit.vine-strip | 36k | 80 | L0×10, L1×34, L2×36 | 2,568 / 1,038 / 296 | L0 42px ×9.4, L1 14px ×34.0 | 83k | 72k |
| 9 | scenery all-lake-bed | 35k | 4 | — | none | — | 140k | 70k |
| 10 | crag.kit.outcrop-talus-2 | 31k | 29 | L0×7, L1×18, L2×4 | 2,499 / 708 / 192 | L0 117px ×1.2, L1 39px ×3.0 | 77k | 62k |

Shadow passes (all cascades, 5.38M): greyhaven.nature.tree.conifer 1,167k, greyhaven.nature.tree.broadleaf 842k, greyhaven.fort.settlement 342k, unit shadow proxies 198k, scenery terrain (extra-path) 197k, river-stones.kit.bank-1 143k, scenery all-lake-bed 140k, scenery all-far 123k, humanoid figures (skinned, no LOD) 109k, scenery terrain (ground-grass) 101k

Assets without an LOD chain that matter: `greyhaven.fort.settlement` (92,988 tris, the whole
authored Outpost settlement, drawn in every pose that sees the Outpost, all four cascades),
humanoid unit figures (29–46k tris each; units only have simplified shadow proxies),
`shrine.kit.cave-tunnel` (6,528 tris, underground), and the scenery terrain chunks (their cost
is per-pixel terrain shading more than triangles; see the browser's per-label times).

The two trees are the largest asset in every pass but ruins-glade's camera view (where the
Outpost's units lead): 27–66 % of camera triangles and 37–65 % of shadow triangles. L1
(2,700 tris) is their most-drawn level and is drawn until a tree is 54 px across, about six times
more triangles than that size needs; the switch to L2 is conservative because L2 is a shell
without leaf cards (visible in the comparison shots), hence recommendation 4.

## Browser (one run each, `scripts/profile-browser.py --size 1920x1080 --quality high --no-sweep`)

Same machine and GPU, headless Chromium 159 on ANGLE/Vulkan, the built `web/dist` of this main.
The browser draws through three.js on WebGL 2 and render-engine on WebGPU; its scenario views are
the script's own (dense woods, dense hub, western lake, overview), not the native poses.

| Renderer | Scenario | fps | rAF interval p50 | CPU per frame p50 | GPU p50 | draws / frame | triangles / frame |
| --- | --- | --- | --- | --- | --- | --- | --- |
| WebGPU | idle | 30.0 | 33.3 | 5.7 | n/a | 2,691 | 5.60M |
| WebGPU | move-rotate | 28.6 | 33.3 | 6.1 | n/a | 2,265 | 5.04M |
| WebGPU | dense-woods | 29.8 | 33.3 | 5.4 | n/a | 1,625 | 7.84M |
| WebGPU | dense-hub | 30.0 | 33.3 | 5.9 | n/a | 2,678 | 8.92M |
| WebGPU | western-lake | 30.0 | 33.3 | 5.1 | n/a | 1,446 | 7.08M |
| WebGPU | overview | 30.0 | 33.3 | 7.1 | n/a | 3,534 | 9.47M |
| WebGL 2 | idle | 25.5 | 33.3 | 20.7 | 17.5 | 8,750 | 4.70M |
| WebGL 2 | move-rotate | 19.0 | 33.4 | 24.0 | 19.7 | 8,692 | 4.85M |
| WebGL 2 | dense-woods | 22.5 | 33.4 | 21.8 | 19.0 | 2,986 | 6.01M |
| WebGL 2 | dense-hub | 26.7 | 33.3 | 19.4 | 16.8 | 4,839 | 6.25M |
| WebGL 2 | western-lake | 27.9 | 33.3 | 15.3 | 15.3 | 2,457 | 4.18M |
| WebGL 2 | overview | 19.2 | 50 | 30.1 | 25.4 | 4,394 | 5.42M |

WebGL 2 GPU time per pass, median ms:

| Scenario | sun-cascade-0 | sun-cascade-1 | sun-cascade-2 | main-opaque | main-opaque:terrain | main-opaque:kits | main-opaque:grass | main-opaque:nature-leaves | main-opaque:units | main-transparent | sky-composite |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| idle | 2.42 | 1.33 | 0.56 | 11.49 | 1.96 | 1.98 | 2.53 | 0.18 | 1.09 | 0.26 | 0.81 |
| move-rotate | 2.78 | 2.14 | 2.07 | 11.35 | 1.81 | 2.29 | 2.12 | 0.17 | 1.02 | 0.35 | 0.89 |
| dense-woods | 2.43 | 0.57 | 0.00 | 12.64 | 5.38 | 1.48 | 0.04 | 1.86 | — | 0.55 | 0.68 |
| dense-hub | 2.30 | 0.00 | 0.00 | 10.80 | 3.92 | 0.88 | 0.80 | 0.83 | 0.44 | 0.29 | 0.68 |
| western-lake | 1.64 | 0.53 | 0.71 | 9.51 | 3.94 | 1.71 | 0.01 | 1.53 | — | 1.59 | 0.68 |
| overview | 2.16 | 0.57 | 0.00 | 16.95 | 6.76 | 2.53 | 1.06 | 1.03 | 1.27 | 0.57 | 0.81 |

- WebGPU: the animation-frame interval sits at 33.3 ms (30 fps) in every scenario with a
  renderer CPU time of 5–7 ms; the script has no GPU timing on WebGPU, so whether the GPU or the
  headless page's frame pacing holds it there is not established by this run. It submits
  1,446–3,534 draws and 5.0–9.5M triangles per frame, close to the native frame's camera,
  shadow and reflection triangles combined.
- WebGL 2: the CPU frame (15–30 ms median) alone is past the 16.7 ms budget, so the browser on
  WebGL 2 is **CPU-bound**, and fewer draws matter there (2,457–8,750 draws per frame, each
  `WEBGL_multi_draw` entry counted). On the GPU, the main opaque pass dominates (9.5–17 ms) and
  terrain is its largest item (3.9–6.8 ms in four of six scenarios): per-pixel terrain shading,
  not polygons.

## Raw data

- `native-runs.json`: per experiment and pose, the median, range, spread and per-round values of
  every CPU span, every pass's GPU time and render-engine's work counts; the draw dumps' triangles
  and draws per view and top assets per camera, shadow and reflection pass.
- `browser-webgpu.json`, `browser-webgl2.json`: the two `profile-browser.py` reports.

## Tables

### Baseline GPU per pass (ms)

| Pose | GPU total | shadow (all) | nearest cascade | water reflection | lit opaque | sky (compute) | render sky | water | transparent | particles | bloom | tone map |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | **14.35** | 2.52 | 1.05 | 2.87 | 7.96 | 0.51 | 0.17 | 0.01 | 0.00 | 0.08 | 0.19 | 0.05 |
| ruins-glade | **22.25** | 2.58 | 0.62 | 9.72 | 8.99 | 0.46 | 0.18 | 0.04 | 0.00 | 0.08 | 0.19 | 0.05 |
| ruins-night | **12.10** | 0.00 | 0.00 | 5.61 | 5.46 | 0.47 | 0.17 | 0.01 | 0.00 | 0.08 | 0.19 | 0.05 |
| woods | **25.58** | 2.63 | 0.55 | 13.22 | 8.53 | 0.47 | 0.18 | 0.15 | 0.02 | 0.22 | 0.19 | 0.04 |
| stillwater-night | **13.97** | 0.00 | 0.00 | 7.14 | 4.67 | 0.45 | 0.17 | 0.32 | 0.01 | 0.90 | 0.19 | 0.04 |
| hub | **13.84** | 1.83 | 0.32 | 5.54 | 5.46 | 0.46 | 0.17 | 0.03 | 0.02 | 0.09 | 0.19 | 0.04 |

### Baseline CPU and work

| Pose | wall frame | presentation | instances | prepare | encode | camera draws | shadow + reflection draws | camera triangles | shadow + reflection triangles |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 19.0 | 1.25 | 0.42 | 1.54 | 0.11 | 315 | 865 | 1.55M | 4.62M |
| ruins-glade | 28.9 | 1.44 | 0.53 | 2.10 | 0.28 | 1259 | 3095 | 2.63M | 8.11M |
| ruins-night | 17.6 | 1.64 | 0.66 | 1.48 | 0.13 | 331 | 353 | 1.69M | 2.39M |
| woods | 33.0 | 1.86 | 0.83 | 2.44 | 0.24 | 389 | 1716 | 2.45M | 8.18M |
| stillwater-night | 19.0 | 1.51 | 0.59 | 1.37 | 0.10 | 220 | 187 | 1.20M | 1.59M |
| hub | 21.1 | 1.73 | 0.71 | 2.44 | 0.27 | 615 | 3089 | 2.42M | 9.04M |

### Triangles submitted per view (base dump, millions)

| Pose | main | shadow-cascade0 | shadow-cascade1 | shadow-cascade2 | shadow-cascade3 | reflection0 | reflection1 | total |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 1.55 (315) | 0.51 (147) | 0.76 (178) | 1.24 (216) | 1.83 (209) | 0.76 (165) | 0.76 (166) | 7.41 |
| ruins-glade | 2.63 (1259) | 0.44 (110) | 1.12 (227) | 1.94 (898) | 2.87 (1044) | 1.51 (531) | 2.16 (1182) | 12.68 |
| ruins-night | 1.69 (333) | — | — | — | — | 1.19 (176) | 1.20 (177) | 4.08 |
| woods | 2.45 (389) | 0.26 (63) | 0.62 (172) | 1.82 (632) | 3.57 (997) | 2.08 (248) | 1.64 (236) | 12.45 |
| stillwater-night | 1.20 (220) | — | — | — | — | 1.59 (187) | — | 2.79 |
| hub | 2.42 (615) | 0.26 (66) | 0.59 (669) | 1.31 (920) | 3.22 (1081) | 2.49 (640) | 2.48 (633) | 12.76 |

### Experiments: GPU ms saved against baseline


**(a) one LOD level coarser**

| Pose | GPU total | saved | shadow | reflection | lit opaque | other | wall frame saved | camera tris | shadow + refl tris | shadow + refl draws |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 7.89 | **6.46** | 1.37 | 2.03 | 3.09 | -0.03 | 6.1 | 1.55M → 0.72M | 4.62M → 2.15M | 865 → 757 |
| ruins-glade | 15.41 | **6.84** | 0.93 | 3.36 | 2.58 | -0.03 | 6.1 | 2.63M → 1.87M | 8.11M → 4.81M | 3095 → 2993 |
| ruins-night | 5.72 | **6.38** | 0.00 | 4.27 | 2.09 | 0.02 | 7.0 | 1.69M → 0.79M | 2.39M → 1.09M | 353 → 301 |
| woods | 11.82 | **13.76** | 1.02 | 9.12 | 3.69 | -0.07 | 15.2 | 2.45M → 1.18M | 8.18M → 3.91M | 1716 → 1624 |
| stillwater-night | 6.49 | **7.48** | 0.00 | 5.50 | 1.95 | 0.02 | 7.8 | 1.20M → 0.67M | 1.59M → 0.64M | 187 → 165 |
| hub | 10.11 | **3.73** | 0.73 | 1.33 | 1.66 | 0.02 | 4.2 | 2.42M → 1.41M | 9.04M → 5.26M | 3089 → 2978 |

**(b) coarsest LOD everywhere**

| Pose | GPU total | saved | shadow | reflection | lit opaque | other | wall frame saved | camera tris | shadow + refl tris | shadow + refl draws |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 6.71 | **7.64** | 1.61 | 1.95 | 4.11 | -0.03 | 2.5 | 1.55M → 0.41M | 4.62M → 1.20M | 865 → 598 |
| ruins-glade | 11.27 | **10.98** | 1.42 | 5.39 | 4.21 | -0.03 | 4.8 | 2.63M → 1.57M | 8.11M → 3.52M | 3095 → 2753 |
| ruins-night | 5.34 | **6.76** | 0.00 | 4.14 | 2.60 | 0.02 | 4.3 | 1.69M → 0.45M | 2.39M → 0.57M | 353 → 253 |
| woods | 11.05 | **14.53** | 1.17 | 9.54 | 3.88 | -0.06 | 11.3 | 2.45M → 0.69M | 8.18M → 2.23M | 1716 → 1434 |
| stillwater-night | 6.42 | **7.55** | 0.00 | 5.67 | 1.86 | 0.02 | 3.5 | 1.20M → 0.47M | 1.59M → 0.27M | 187 → 112 |
| hub | 9.83 | **4.01** | 0.81 | 1.55 | 1.69 | -0.05 | 0.4 | 2.42M → 1.04M | 9.04M → 3.87M | 3089 → 2838 |

**(c1) nature casts its coarsest level**

| Pose | GPU total | saved | shadow | reflection | lit opaque | other | wall frame saved | camera tris | shadow + refl tris | shadow + refl draws |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 13.23 | **1.12** | 1.14 | 0.00 | 0.01 | -0.03 | -2.6 | 1.55M → 1.55M | 4.62M → 2.24M | 865 → 737 |
| ruins-glade | 21.01 | **1.24** | 1.24 | 0.01 | 0.02 | -0.02 | -3.5 | 2.63M → 2.63M | 8.11M → 5.10M | 3095 → 2977 |
| ruins-night | 12.07 | **0.03** | 0.00 | 0.03 | 0.01 | -0.01 | -3.0 | 1.69M → 1.69M | 2.39M → 2.39M | 353 → 353 |
| woods | 24.43 | **1.15** | 1.08 | 0.05 | 0.01 | 0.01 | -0.7 | 2.45M → 2.45M | 8.18M → 5.12M | 1716 → 1626 |
| stillwater-night | 13.92 | **0.05** | 0.00 | 0.03 | 0.02 | 0.01 | -1.8 | 1.20M → 1.20M | 1.59M → 1.59M | 187 → 187 |
| hub | 13.13 | **0.71** | 0.77 | -0.04 | 0.01 | -0.03 | -2.2 | 2.42M → 2.42M | 9.04M → 6.67M | 3089 → 3046 |

**(c2) caster cut-off 2 → 8 texels**

| Pose | GPU total | saved | shadow | reflection | lit opaque | other | wall frame saved | camera tris | shadow + refl tris | shadow + refl draws |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 14.35 | **0.00** | 0.01 | 0.01 | -0.01 | -0.01 | -6.1 | 1.55M → 1.55M | 4.62M → 4.56M | 865 → 782 |
| ruins-glade | 22.11 | **0.14** | 0.12 | -0.00 | 0.01 | 0.01 | -1.1 | 2.63M → 2.63M | 8.11M → 7.57M | 3095 → 2506 |
| ruins-night | 12.13 | **-0.03** | 0.00 | -0.01 | -0.02 | -0.01 | -0.4 | 1.69M → 1.69M | 2.39M → 2.39M | 353 → 353 |
| woods | 25.54 | **0.04** | 0.09 | -0.02 | -0.02 | -0.02 | 1.0 | 2.45M → 2.45M | 8.18M → 7.73M | 1716 → 1174 |
| stillwater-night | 13.95 | **0.02** | 0.00 | 0.02 | 0.01 | -0.01 | 0.0 | 1.20M → 1.20M | 1.59M → 1.59M | 187 → 187 |
| hub | 13.79 | **0.05** | 0.08 | -0.03 | 0.00 | -0.00 | 0.3 | 2.42M → 2.42M | 9.04M → 8.56M | 3089 → 2431 |

**reflections at medium**

| Pose | GPU total | saved | shadow | reflection | lit opaque | other | wall frame saved | camera tris | shadow + refl tris | shadow + refl draws |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 12.07 | **2.28** | -0.01 | 2.32 | -0.03 | -0.01 | 1.5 | 1.55M → 1.55M | 4.62M → 3.86M | 865 → 699 |
| ruins-glade | 15.58 | **6.67** | -0.02 | 6.77 | -0.03 | -0.05 | 6.4 | 2.63M → 2.63M | 8.11M → 5.95M | 3095 → 1913 |
| ruins-night | 7.60 | **4.50** | 0.00 | 4.53 | -0.02 | -0.01 | 5.7 | 1.69M → 1.69M | 2.39M → 1.19M | 353 → 176 |
| woods | 16.19 | **9.39** | -0.02 | 9.43 | -0.02 | -0.01 | 11.3 | 2.45M → 2.45M | 8.18M → 6.54M | 1716 → 1480 |
| stillwater-night | 9.76 | **4.21** | 0.00 | 4.21 | -0.00 | 0.00 | 4.7 | 1.20M → 1.20M | 1.59M → 1.59M | 187 → 187 |
| hub | 9.87 | **3.97** | -0.02 | 4.02 | -0.01 | -0.02 | 5.0 | 2.42M → 2.42M | 9.04M → 6.56M | 3089 → 2456 |

**reflections off**

| Pose | GPU total | saved | shadow | reflection | lit opaque | other | wall frame saved | camera tris | shadow + refl tris | shadow + refl draws |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ruins-arch | 11.52 | **2.83** | 0.00 | 2.87 | -0.02 | -0.02 | 2.0 | 1.55M → 1.55M | 4.62M → 3.10M | 865 → 534 |
| ruins-glade | 12.65 | **9.60** | -0.02 | 9.72 | -0.04 | -0.06 | 9.9 | 2.63M → 2.63M | 8.11M → 4.43M | 3095 → 1380 |
| ruins-night | 6.51 | **5.59** | 0.00 | 5.61 | -0.02 | 0.00 | 6.2 | 1.69M → 1.69M | 2.39M → 0.00M | 353 → 0 |
| woods | 12.49 | **13.09** | -0.03 | 13.22 | -0.02 | -0.08 | 15.1 | 2.45M → 2.45M | 8.18M → 4.46M | 1716 → 1232 |
| stillwater-night | 6.82 | **7.15** | 0.00 | 7.14 | -0.01 | 0.02 | 6.4 | 1.20M → 1.20M | 1.59M → 0.00M | 187 → 0 |
| hub | 8.34 | **5.50** | -0.03 | 5.54 | -0.00 | -0.01 | 5.9 | 2.42M → 2.42M | 9.04M → 4.07M | 3089 → 1816 |

### Noise

| Config | ruins-arch | ruins-glade | ruins-night | woods | stillwater-night | hub |
| --- | --- | --- | --- | --- | --- | --- |
| base | 14.28–14.38 (1 %) | 22.22–22.27 (0 %) | 12.10–12.14 (0 %) | 25.57–25.63 (0 %) | 13.92–13.98 (0 %) | 13.81–13.92 (1 %) |
| base-early | 14.40–22.62 (54 %) | 22.17–35.32 (59 %) | 12.18–19.00 (44 %) | 25.51–34.96 (37 %) | 13.85–19.35 (39 %) | 13.87–22.30 (46 %) |
| lod-plus1 | 7.82–7.91 (1 %) | 15.39–15.52 (1 %) | 5.72–5.77 (1 %) | 11.75–11.84 (1 %) | 6.47–6.51 (1 %) | 10.11–10.21 (1 %) |
| lod-coarsest | 6.70–6.71 (0 %) | 11.25–11.27 (0 %) | 5.34–5.36 (0 %) | 11.01–11.56 (5 %) | 6.38–9.48 (48 %) | 9.80–9.86 (1 %) |
| shadow-coarsest | 13.20–13.26 (0 %) | 20.96–21.10 (1 %) | 12.06–17.89 (48 %) | 24.37–24.48 (0 %) | 13.87–17.90 (29 %) | 13.10–37.23 (184 %) |
| caster-texels8 | 14.30–14.36 (0 %) | 22.01–22.19 (1 %) | 12.05–12.14 (1 %) | 25.33–25.61 (1 %) | 13.93–13.96 (0 %) | 13.75–13.87 (1 %) |
| reflections-medium | 12.07–13.57 (12 %) | 15.57–15.70 (1 %) | 7.59–9.67 (27 %) | 16.11–16.25 (1 %) | 9.76–11.25 (15 %) | 9.85–12.12 (23 %) |
| reflections-off | 11.51–11.53 (0 %) | 12.64–17.83 (41 %) | 6.51–10.67 (64 %) | 12.41–16.44 (32 %) | 6.82–9.54 (40 %) | 8.29–10.67 (28 %) |

## Unconfirmed lead: `bloom_upsample` in `woods` (#1790)

An agent's sweep on 2026-12-09 (main `eca23975`) measured the `bloom_upsample` pass at **1.34 ms in `woods` against 0.12–0.13 ms in every other view**. The pass runs at constant resolution, so a tenfold spread is suspicious. It comes from **one native run on a shared GPU and is unconfirmed**; the sweep listed it for routing to render-engine ([finding](https://github.com/moenarch-games/mmorpg/issues/1790#issuecomment-7543107110)). The earlier runs in this report do not show it: `native-runs.json` has 0.12 ms for the pass in `woods` in the 1080p experiments, as in the other poses.

## What one level coarser looks like

The woods pose as shipped (top) and with (a), every placement one level coarser (bottom),
`MMORPG_PROFILE_SHOTS` after the timed frames: mid-distance broadleaf and conifer canopies turn
into smooth shells.

![woods as shipped and one LOD level coarser](woods-base-vs-lod-plus1.jpg)
