# Lit ambient life (#1759)

Butterflies, dust and leaves are shaded by the scene's lights (render-engine's diffuse particle
lighting) now that render-engine#285's stalls no longer reproduce. Fireflies keep their HDR colour.

Native, `outpost_frame_time` at 1920×1080 on an RTX 3060 Ti (Vulkan), shots after 600 frames
(10 s of particle simulation). `MMORPG_PROFILE_VARIANTS` knob `life=unlit` draws the frame before,
`life=off` without the ambient life.

- `glade-lit.jpg`, `glade-unlit.jpg`, `path-lit.jpg`: the Wolfrun ruins key art on high.
- `lit-vs-unlit-crops.jpg`: the glade (top) and the path (bottom) cropped where the butterflies fly,
  lit left, unlit right. In sun they read about as before; in shade they darken with the ground.

## Frame time

Variants alternated in two processes per preset (lit first, then unlit first); fastest median of
each side, under the GPU timing lock. Contaminated: Blender and a browser held GPU contexts before
and after; wall times swung with the shared CPU, the GPU times did not.

| View | Preset | Frame lit / unlit (ms) | GPU lit / unlit (ms) | `particles` pass lit / unlit (ms) |
| --- | --- | --- | --- | --- |
| wolfrun-ruins-glade | high | 16.85 / 15.70 | 10.14 / 10.08 | 0.124 / 0.108 |
| wolfrun-ruins-path | high | 15.42 / 15.79 | 9.82 / 9.81 | 0.111 / 0.092 |
| wolfrun-ruins-glade | medium | 13.33 / 13.13 | 7.92 / 7.91 | 0.122 / 0.104 |
| wolfrun-ruins-path | medium | 12.45 / 13.22 | 7.73 / 7.72 | 0.110 / 0.091 |

Lighting costs the particle pass about 0.02 ms; no frame stalled past the first (the slowest
glade frame on high came from the cold first view).

## Lake mist

`mist-without-with-life.jpg`: Stillwater from the dock in the morning (top) and from the eastern
shore by day (bottom), without the ambient life left and with it right, alternated
(`nolife`, `life`, `nolife`, `life` in one process). The mist's wisps lie differently whenever the
ambient emitters run, the same way each time: the water under the dock view is 2.4–2.9 grey
levels darker with them, under the shore view 4.4 brighter. Adding emitters rearranges the
existing mist (its spawns are not independent of the other emitters) but does not consistently
thin it, so no render-engine issue was filed.
