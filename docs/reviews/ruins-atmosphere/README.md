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
