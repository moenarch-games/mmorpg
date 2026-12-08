# Wolfrun ruins: ground mist, light shafts and reflection levels (#1713)

Render plan phase 3 at the art-direction testbed: render-engine's height fog mist volumes (#295),
light shafts (#296) and coarser nature in the water reflections (#297), adopted as described in
`docs/NATIVE_CLIENT.md` and Atlas 6.3.i1713. Each image is the same build without (left) and with
(right) these effects, 1920×1080, native client.

| Pose (hour) | High | Medium |
| --- | --- | --- |
| Arch (17.6, low sun through the gate) | ![arch, high](arch-high.jpg) | ![arch, medium](arch-medium.jpg) |
| Glade (12.5) | ![glade, high](glade-high.jpg) | ![glade, medium](glade-medium.jpg) |
| Path (15.5) | ![path, high](path-high.jpg) | ![path, medium](path-medium.jpg) |
| Dusk (18.75) | ![dusk, high](dusk-high.jpg) | ![dusk, medium](dusk-medium.jpg) |

## Look

- **Mist** (`content/greyhaven/mist.json`): one hard-faced box over the precinct, thick on the
  ground and thinning with height (falloff 0.5/m) to a haze the shafts show in, and two sunk
  spheres that leave knee-high caps at the tomb and along the processional way. No zone-wide layer.
- **Glow:** the area's own sun glow, 0.45 at noon to 0.9 at golden hour (render-engine's example
  uses 0.12), exponent 5 to 8; its colour follows the distance fog's sun glow.
- First tries were too heavy (a milky frame at the arch, grey wash on the path); the shipped
  densities keep the stone and grass readable at eye height. Under #1710's old-growth oak the
  path's shaded foreground still takes a light cool veil (the fog's colour is not shadowed);
  the caps' densities in `mist.json` are the knob.

## Frame time

`outpost_frame_time` (release), RTX 3060 Ti, Vulkan, 1920×1080, 120 frames per view, median GPU ms
over frames 31–120, under the machine's GPU lock, on main with #1710 and #1714.
`MMORPG_PROFILE_PHASE3=both`: one process times each pose without, then with the effects. A
second run of the shipped mist (thinner, same volumes) is within 0.2 ms of the "after" column.

| Pose | High before | High after | Medium before | Medium after |
| --- | ---: | ---: | ---: | ---: |
| Arch | 14.31 | 17.24 | 12.32 | 14.49 |
| Glade | 18.44 | 19.00 | 14.07 | 15.44 |
| Path | 11.85 | 14.32 | 10.31 | 12.28 |
| Dusk | 7.32 | 8.61 | 6.65 | 7.91 |

Budgets (render plan): high 16.7 ms at 1080p, medium 60 fps. Medium is within at every pose. On
high the path and dusk are within, the arch is 0.5 ms over, and the glade was over before this
change (its water reflections; the frame-budget study covers it).

With #1707 (render plan phase 1: grade, wind, backlit leaves, SSAO on high) merged, the arch on high
is 20.21 ms before and 21.58 ms after (+1.4 ms: lit pass +1.1, shafts 0.8 + 0.15 composite); the
overage there is now mostly phase 1's (SSAO prepass about 1.8 ms, backlit leaves).

Where the time goes (high): the lit pass grows by 1.3–2.0 ms (the mist integrated per lit
fragment: 2.0 at the arch, 1.9 at the glade, 1.7 at the path, 1.3 at dusk), the shafts take
0.7–0.8 ms plus 0.14 ms composite where the sun is in front (arch, path; skipped at the glade's
noon sun and after sunset; 0.2 + 0.2 ms at half resolution on medium), and the glade's water
reflection drops from 3.9 to 2.6 ms with nature one level coarser (medium 1.6 to 0.9 ms). The
mist's cost is per lit fragment and grows with the volumes: a first cut of five (two soft boxes,
three spheres) cost 2.4–3.8 ms of lit pass at these poses, which is why the area keeps three.

Not measured: browser frame times (WebGL 2 draws the mist without shafts; WebGPU as native).

## Performance pass (#1719)

Owner on #1716: "I really like the atmospheric light. Now try to make it faster." Same harness,
machine and settings as above (1920×1080, 120 frames, median GPU ms over frames 31–120), on #1716
with #1707 merged. One process per profile times every pose in four variants
(`MMORPG_PROFILE_VARIANTS`, `docs/NATIVE_CLIENT.md`): **before** (the old shadow levels and, on
high, full-resolution shafts), **after** (as shipped), and each without the meadow grass and
flower cards (`nograss`, a review switch only; the grass is being reworked in render-engine).

Shipped:

1. **Coarser nature shadow casters** (`SHADOW_LEVEL_FLOORS` `[0, 0, 1, 1]` → `[0, 2, 2, 2]`): the
   nearest cascade keeps the drawn level with its leaf cards (the dappled light round the viewer
   and the shafts through the canopy); the other three take the second level (bark and opaque
   canopy core, rocks' and ruins' third mesh). Shadow passes −1.0 to −1.2 ms on high, −0.4 to
   −0.5 ms on medium. Mid-distance canopies self-shadow a little less (glade: 2.6 % of pixels
   move by more than 8 of 255; arch 1.3 %, path 0.8 %).
2. **Half-resolution light shafts on high** (`content/settings/graphics-quality.json`, as on
   medium): 0.95 → 0.38 ms at the arch, 0.82 → 0.37 ms on the path; at the arch 1.6 % of pixels
   move by more than 8 and the rays look the same.

| Pose | Variant | GPU | shadow | AO prepass | lit opaque | shafts + composite | reflection |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **High** | | | | | | | |
| arch | before | 22.00 | 3.01 | 1.86 | 14.36 | 0.95 | 0.15 |
| arch | after | **20.53** | 1.81 | 1.80 | 13.89 | 0.38 | 0.15 |
| arch | before, no grass | 17.20 | 2.68 | 1.54 | 10.36 | 0.93 | 0.15 |
| arch | after, no grass | **15.57** | 1.55 | 1.52 | 10.13 | 0.38 | 0.15 |
| glade | before | 24.21 | 2.65 | 2.05 | 14.99 | 0.19 | 2.68 |
| glade | after | **23.41** | 1.61 | 2.07 | 15.13 | 0.26 | 2.68 |
| glade | before, no grass | 20.56 | 2.42 | 1.82 | 12.05 | 0.19 | 2.56 |
| glade | after, no grass | **19.81** | 1.41 | 1.84 | 12.19 | 0.25 | 2.56 |
| path | before | 17.89 | 2.23 | 1.59 | 11.51 | 0.82 | 0.15 |
| path | after | **16.50** | 1.31 | 1.59 | 11.46 | 0.37 | 0.15 |
| path | before, no grass | 14.57 | 2.08 | 1.38 | 8.66 | 0.81 | 0.15 |
| path | after, no grass | **13.20** | 1.18 | 1.38 | 8.64 | 0.37 | 0.15 |
| dusk | before | 11.74 | — | 1.78 | 8.23 | — | 0.14 |
| dusk | after | **11.72** | — | 1.78 | 8.21 | — | 0.14 |
| dusk | before, no grass | 10.04 | — | 1.62 | 6.78 | — | 0.14 |
| dusk | after, no grass | **10.01** | — | 1.61 | 6.75 | — | 0.14 |
| **Medium** | | | | | | | |
| arch | before | 17.06 | 1.94 | 1.50 | 11.60 | 0.38 | 0.10 |
| arch | after | **16.63** | 1.48 | 1.49 | 11.65 | 0.38 | 0.10 |
| arch | after, no grass | **12.29** | 1.26 | 1.21 | 7.94 | 0.38 | 0.10 |
| glade | before | 18.26 | 1.58 | 1.74 | 12.30 | 0.26 | 0.88 |
| glade | after | **17.93** | 1.12 | 1.74 | 12.40 | 0.26 | 0.89 |
| glade | after, no grass | **14.46** | 0.96 | 1.52 | 9.48 | 0.25 | 0.82 |
| path | before | 14.51 | 1.49 | 1.31 | 9.76 | 0.36 | 0.10 |
| path | after | **14.12** | 1.00 | 1.32 | 9.80 | 0.36 | 0.10 |
| path | after, no grass | **10.84** | 0.89 | 1.11 | 6.97 | 0.36 | 0.10 |
| dusk | before | 10.05 | — | 1.42 | 7.07 | — | 0.09 |
| dusk | after | **10.12** | — | 1.42 | 7.13 | — | 0.09 |
| dusk | after, no grass | **8.40** | — | 1.26 | 5.66 | — | 0.09 |

Medium without grass, before: arch 12.74, glade 14.78, path 11.26, dusk 8.34. Dusk has no sun
shadows or shafts (the sun is down); its differences are noise. At the arch's last frame the
shadow views drew 3.47 M triangles before and 1.40 M after (`prepare_work`, one frame; which far
cascades redraw alternates).

Result: on high the path is now within 16.7 ms, dusk was; the **arch (20.5) and glade (23.4)
stay over**. Without the grass the arch is within (15.6), the glade is not (19.8). The grass
(cards drawn with every lit-pass effect, plus their shadows and prepass) costs 3.3–4.9 ms on high
and 3.3–4.3 ms on medium at these poses: that is what the grass rework has to win. Medium (60 fps
budget) is over at the arch (16.6) and glade (17.9) since #1707 turned its ambient occlusion on;
without grass every pose is well within.

Shots, before (left) and after (right), 1920×1080 frames halved; full-size PNGs of every variant
were kept outside the repository:

| Pose | High | Medium |
| --- | --- | --- |
| Arch | ![arch, high](perf-arch-high.jpg) | ![arch, medium](perf-arch-medium.jpg) |
| Glade | ![glade, high](perf-glade-high.jpg) | ![glade, medium](perf-glade-medium.jpg) |
| Path | ![path, high](perf-path-high.jpg) | ![path, medium](perf-path-medium.jpg) |
| Dusk | ![dusk, high](perf-dusk-high.jpg) | ![dusk, medium](perf-dusk-medium.jpg) |

With and without the grass (after, high): ![arch](perf-arch-high-nograss.jpg)
![glade](perf-glade-high-nograss.jpg)

### Tried and not shipped

Measured in the same way on high (GPU ms saved against the shipped frame of the time; pixels
moving by more than 8 of 255):

- **Coarser levels in the nearest cascade too** (`[1, 2, 2, 2]`, `[2, 2, 2, 2]`): another 0.6 to
  0.9 ms, but the canopy over the arch loses its self-shadow and the dapple on the arch's top
  goes (arch 10–15 % of pixels). The far three only (`[0, 1, 2, 2]`) saves half as much as the
  shipped `[0, 2, 2, 2]`.
- **Water reflections** at 0.35 scale, one plane or two levels coarser: 0.4–1.1 ms at the glade
  with no visible change there (its water is hidden behind the ruins), but at Stillwater Lake
  5–30 % of pixels move. Not a look-kept change for high everywhere.
- **Ambient occlusion `low` on high**: 0.12 ms (the prepass, not the occlusion, is the cost).

### What is left, ranked (high, arch and glade)

| # | Change | Where | Expected saving | Look |
| --- | --- | --- | --- | --- |
| 1 | **Grass rework** (in progress in render-engine) | lit pass, shadows, prepass | up to 4.9 ms (arch), 3.6 (glade): all of the grass's cost | the rework's own |
| 2 | **Foliage transmission's shadow with one tap**: backlit leaves look up the sun's shadow a second time per fragment with the full 13-tap filter (`lit.wgsl`, the transmitted lobe) | render-engine | **measured** with backlit leaves off on high: 1.4 ms (arch), 1.5 (glade), 0.7 (path); one hardware tap or the front lookup's result keeps most of that | backlit off moved 0.3–0.6 % of pixels; a cheaper tap should move fewer |
| 3 | **Skip reflection planes whose water is hidden** (occlusion, not just frame coverage, render-engine #290's test) | render-engine | glade 2.7 ms (its reflection draws for water the ruins hide) | none where the water is hidden |
| 4 | **Mist as one full-screen pass over depth** instead of per lit fragment (every overdrawn leaf card and grass blade pays it now) | render-engine | most of the mist's 2.1 ms at the arch (phase 3 off: lit pass 14.2 → 12.0 ms) | same mist |
| 5 | **SSAO prepass sharing the main depth** (or the main pass reusing it) | render-engine | most of the 1.5–2.1 ms prepass | none |
| 6 | Canopy shadow proxies that keep self-shadowing (the core shell grown to the cards' extent) for the nearest cascade | mmorpg / asset-tooling | up to 0.9 ms more (the `[2, 2, 2, 2]` saving) | to be judged |

With 1 at about half of the grass's cost, 2 and the shipped changes, the arch would be near
16.7 ms on high; the glade also needs 3.

## render-engine #301 adopted (#1731)

render-engine at 48c6c09: ambient occlusion works from the main pass's depth instead of its own
depth and normal prepass (`AmbientOcclusionDepth::MainPass`, #302), the mist volumes are
integrated once per frame in a grid (#305, on by default), and a reflection plane whose water is
hidden draws no pass (#307, on by default). Median GPU ms, 1080p, RTX 3060 Ti, 120 frames per
view, one process per preset; "#1721" is the after column of the performance pass above.

| Pose | High #1721 | High now | High, SSAO off | Medium #1721 | Medium now | Medium, SSAO off |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Arch | 20.53 | **17.71** | 16.45 | 16.63 | **14.89** | 13.80 |
| Glade | 23.41 | **20.49** | 19.18 | 17.93 | **16.24** | 15.09 |
| Path | 16.50 | **14.85** | 13.70 | 14.12 | **12.67** | 11.66 |
| Dusk | 11.72 | **10.13** | 9.01 | 10.12 | **8.72** | 7.77 |

Medium is now within 60 fps at every pose. The occlusion costs 1.1–1.3 ms instead of the
prepass's 1.5–2.1 ms (its own passes are 0.5 ms; the rest is the lit pass reading it). On high
the arch is 1.0 ms and the glade 3.8 ms over 16.7 ms: the glade's lake is in view there, so its
reflection (1.9 ms) still draws. What is left is items 1, 2 and 6 of the ranked list above (the
grass rework, the backlit leaves' second shadow lookup, canopy proxies).
