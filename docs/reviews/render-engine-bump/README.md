# render-engine 2cabce2 → 07d4ea1 (#1791)

The game's render-engine and three-lighting move together from `2cabce2` (three-lighting
`abb53b7`) to `07d4ea1`, the 17 render-engine PRs of the vegetation night plus the grass scatter
(render-engine #368, not enabled here: #1809) and the grass's `cover_clumping` (render-engine
#375). This PR's first push pinned `678b4a8`, which grew Southmeadow's thinner grass as clumps
over pale ground; `07d4ea1` thins it evenly again. Native client, `outpost_frame_time` at
1920 × 1080 on the RTX 3060 Ti, Greyhaven at the zone's hour, the `high` preset. Each still is
the view's frame after 240 timed frames: before, then after; the grass stills show the first
push between them. Both sides of every still were rendered from the same bundles.

| Pose | Still |
| --- | --- |
| Southmeadow (`southmeadow`): the grass field at third-person height; before, first push, after | [southmeadow.jpg](southmeadow.jpg) |
| Eastdown's meadow (`eastdown`) from the Downs' edge; before, first push, after | [eastdown.jpg](eastdown.jpg) |
| Wolfrun Woods' edge over the brook (`forest-edge`) | [forest-edge.jpg](forest-edge.jpg) |
| A highland crag's outcrops in the meadow (`crag-highland`) | [crag-highland.jpg](crag-highland.jpg) |
| The basin's north spire, close (`crag-basin`) | [crag-basin.jpg](crag-basin.jpg) |
| The forest edge with MSAA and the crown, TAA and the crown, MSAA without the crown | [forest-edge-crown-taa.jpg](forest-edge-crown-taa.jpg) |

What changes in the frame:

- **Grass** (render-engine #346, #352, #367, #376): blades share their clump's height, colour
  and lean, darken with their depth in the canopy, take a sheen against the sun, and a few per
  clump grow broad (`mmorpg_presentation::grass::Species::broad_blades`). Partial coverage still
  thins evenly, as before: `Species::cover_clumping` is 0 for the sward, tall and dry grass and
  0.5 for the tussocks. render-engine #346 had tied that thinning to `clumping` and grew it as
  whole clumps with the ground between, paler than the sward, at Southmeadow and Eastdown (the
  first push); render-engine #375 separated the two. The tussocks' value changes no visible pixel
  in the eight views tried (Southmeadow, Eastdown, Barrowdown's hillside, the brook, Stillwater's
  shore, the forest edge, both crags: at most 0.5 % of pixels move between 0 and 1).
- **Trees and bushes** (render-engine #353): the nature kit's trees and bushes and the old-growth
  kit's ancient trees shade their leaves by a crown volume fitted to their full-detail leaf
  cards (the kits declare none): a lit and a shaded side, a darker interior, a leaf sheen; their
  bark takes the crown's interior shade alone.
- **Crags and monuments** (render-engine #330, asset-tooling #1024, #1034, #1054): every level
  the descriptors' `lodBake` lists draws as its baked variant, its normal map in object space
  baked from the most detailed source (`default.baked` … `lod3.baked` of the crag's outcrops,
  `lod2.baked` and `lod3.baked` of the monuments), with the bake's occlusion where it has one.
- **Normal maps** (render-engine #363): generated tangents follow glTF's bitangent sign, so
  normal-mapped kit stone, bark and rock no longer show inverted relief.
- **The masked depth prepass** (render-engine #334): cut-out cards shade only where they are
  seen. Most of the GPU time below.

## Timing

GPU frame milliseconds (`outpost_frame_time`'s median of 240 frames, after 40 warm-up frames),
the before and after binaries alternated over three rounds under the machine-wide GPU lease:
the fastest round of each and the spread. Rounds 1 and 2 of the after binary and 2 and 3 of the
before binary shared the GPU with another session's Chromium (contaminated); the one clean pair
(before round 1, after round 3) gives the same picture.

| View | before | after | clean pair |
| --- | ---: | ---: | ---: |
| hub | 13.10 (2.29) | 10.53 (0.09) | 13.39 → 10.53 |
| woods | 20.12 (0.96) | 11.86 (0.06) | 20.38 → 11.88 |
| vale | 12.84 (0.09) | 8.88 (0.05) | 12.92 → 8.90 |
| southmeadow | 9.42 (0.04) | 8.03 (0.06) | 9.42 → 8.06 |
| forest-edge | 19.71 (0.23) | 11.85 (3.60) | 19.71 → 11.85 |
| crag-highland | 9.45 (0.09) | 7.15 (0.63) | 9.45 → 7.78 |
| crag-basin | 9.38 (0.08) | 7.77 (0.86) | 9.38 → 7.77 |

In the woods the lit opaque part falls from 13.4 to 4.7 ms (the masked depth prepass); the
grass costs up to 0.2 ms more (crag-highland 0.76 → 0.94 ms).

The tables in this section were measured on the first push (`678b4a8`). `07d4ea1`'s even
thinning changes which blades grow, not how many: against `678b4a8`, alternated over three rounds
under the lease with no other compute apps, the fastest GPU median (and spread) of the woods is
12.18 (0.04) → 12.14 (0.05) ms and of Southmeadow 8.03 (1.59) → 7.98 (0.09) ms, its grass pass
0.90 → 0.87 ms.

The same after binary in one process (`MMORPG_PROFILE_VARIANTS`, two clean rounds, GPU ms, the
faster of the two): the crown volume and temporal anti-aliasing against 4× MSAA.

| View | MSAA | TAA | MSAA without the crown |
| --- | ---: | ---: | ---: |
| hub | 10.48 | 10.01 | 10.42 |
| woods | 11.94 | 11.19 | 11.79 |
| vale | 8.87 | 8.05 | 8.83 |
| southmeadow | 8.02 | 7.74 | 7.99 |
| forest-edge | 11.88 | 11.20 | 11.79 |
| crag-highland | 7.00 | 6.75 | 6.97 |
| crag-basin | 7.74 | 8.47 | 7.73 |

## Temporal anti-aliasing

TAA (render-engine #366) is the player's choice, `graphics.anti_aliasing` (MSAA by default),
natively and in the WebGPU world; WebGL 2 keeps MSAA. Per frame it costs 0.25–0.8 ms less GPU
than 4× MSAA in six of the seven views and 0.7 ms more at the close crag. A 5.5 s camera walk
from the Outpost to the forest edge with a fast 90° turn (`review_walk_frames` with
`"antiAliasing": "taa"`) showed no trails behind figures or tree edges; it is a little softer
than MSAA. Listed draws that move carry their model the frame before; a camera jump over 25 m
starts the history over.

Its startup cost, the hub view in a fresh process, its pipelines warmed up after the renderer's
own as the setting applies them, three rounds alternated under the lease (milliseconds):

| | renderer warm-up | TAA's own warm-up | first frame |
| --- | ---: | ---: | ---: |
| MSAA, empty shader cache | 4 276–8 618 | – | 6 914–7 708 |
| TAA, empty shader cache | 3 994–10 944 | 2 321–3 591 | 6 928–8 229 |
| MSAA, warm cache | 262–866 | – | 5 240–10 793 |
| TAA, warm cache | 270–325 | 54–81 | 5 298–5 569 |

A first launch (or one after a driver update) takes 2.3–3.6 s longer with TAA; with a warm
cache, 54–81 ms. That is render-engine#371's cost, so TAA stays opt-in until it is fixed.
