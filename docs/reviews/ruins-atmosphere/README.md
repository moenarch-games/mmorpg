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
  densities keep the stone and grass readable at eye height.

## Frame time

`outpost_frame_time` (release), RTX 3060 Ti, Vulkan, 1920×1080, 120 frames per view, median GPU ms
over frames 31–120, under the machine's GPU lock. Before: `MMORPG_PROFILE_PHASE3=both`, the same
process timing each pose without then with the effects. After: the shipped mist (same volume count
and kinds as the paired run, thinner).

| Pose | High before | High after | Medium before | Medium after |
| --- | ---: | ---: | ---: | ---: |
| Arch | 14.07 | 16.87 | 11.83 | 15.20 (14.12 in the paired run; this run had a stall, p95 39) |
| Glade | 19.00 | 19.56 | 14.21 | 15.49 |
| Path | 11.36 | 14.01 | 9.72 | 11.57 |
| Dusk | 7.04 | 8.30 | 6.38 | 7.53 |

Budgets (render plan): high 16.7 ms at 1080p, medium 60 fps. Medium is within at every pose. On
high the path and dusk are within, the arch is 0.2 ms over, and the glade was over before this
change (its water reflections; the frame-budget study covers it).

Where the time goes (high, after): the lit pass grows by 1.3–2.0 ms (the mist integrated per lit
fragment: 1.9 at the arch, 1.7 at the path, 1.3 at dusk), the shafts take 0.9 ms plus 0.14 ms
composite where the sun is in front (arch, path; skipped at the glade's noon sun and after sunset),
and the glade's water reflection drops from 4.0 to 2.7 ms with nature one level coarser (medium
1.6 to 0.9 ms). The mist's cost is per lit fragment and grows with the volumes: five volumes (two
soft boxes, three spheres) cost 2.4–3.8 ms of lit pass at these poses, which is why the area keeps three.

Not measured: browser frame times (WebGL 2 draws the mist without shafts; WebGPU as native).
