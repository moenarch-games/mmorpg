# Greyhaven's meadow grass as the procedural grass field (#1760)

Greyhaven's meadows were the `greyhaven-meadow` kit's grass cards (ground detail in Southmeadow, the
Outpost, Stillwater's banks and the Wolfrun ruins, cut off at 60 m) natively and in the WebGPU world,
and the WebGL 2 page's own clump field. They are now render-engine's procedural grass field
(render-engine#298) natively and in the WebGPU world and three-lighting's `GrassField` (placed in
module workers, render-engine#338) on WebGL 2, from the same tiles
([Grass and houses](../../GREYHAVEN_REGION.md#grass-and-houses), Atlas 5.1.i1760). Each image is
the same view before (left, `main` at `d8ba0fdd`) and after (right), 1440×900 halved, at the pose's
hour in `scripts/review-poses.json`.

## Native client (high)

| Pose | Before / after |
| --- | --- |
| `southmeadow` (new: the recipe meadow at third-person height, 9:30) | ![southmeadow](native-southmeadow.jpg) |
| `southmeadow-overview` (new, 15:00) | ![southmeadow overview](native-southmeadow-overview.jpg) |
| `outpost-gate` (8:30) | ![outpost gate](native-outpost-gate.jpg) |
| `outpost-overview` (17:12) | ![outpost overview](native-outpost-overview.jpg) |
| `stillwater-shore` (10:00) | ![stillwater shore](native-stillwater-shore.jpg) |
| `barrowdown-well` | ![barrowdown well](native-barrowdown-well.jpg) |
| `eastdown`, against the sun | ![eastdown](native-eastdown.jpg) |
| `wolfrun-ruins-glade` (12:30) | ![wolfrun ruins glade](native-wolfrun-ruins-glade.jpg) |
| `hamlet-cottage`: the lane and the cottage's floor stay bare | ![hamlet cottage](native-hamlet-cottage.jpg) |

The open meadows (Southmeadow, Barrowdown, Eastdown, the hamlets) were bare turf natively and are now
a sward of short meadow grass with tall drifts, tussocks and dry patches, the roads, fields, footprints
and floors kept bare. The composed areas (the Outpost's ground, Stillwater's banks, the Wolfrun ruins)
grow where their cards stood, so they change least; the ruins' glade reads lighter than its cards did.

## Browser (high)

| Lane and pose | Before / after |
| --- | --- |
| WebGPU, `southmeadow` | ![webgpu southmeadow](webgpu-southmeadow.jpg) |
| WebGPU, `barrowdown-well` | ![webgpu barrowdown well](webgpu-barrowdown-well.jpg) |
| WebGL 2, `southmeadow` | ![webgl2 southmeadow](webgl2-southmeadow.jpg) |
| WebGL 2, `barrowdown-well` | ![webgl2 barrowdown well](webgl2-barrowdown-well.jpg) |

`uv run --with playwright scripts/review-shots.py --gpu --renderer webgl2|webgpu --quality high`
(Chromium, ANGLE Vulkan, RTX 3060 Ti). The WebGPU world matches the native frames. On WebGL 2 the
field replaces the page's clump field and its wildflower drifts; the shots wait up to a minute for
the field's blades (`report.json` keeps each pose's grass observation): with three-lighting's
placement workers every pose settled, while the same views placed on the main thread still had 3–18
squares pending after a minute.

## Frame time

`outpost_frame_time` at 1920×1080 per preset, RTX 3060 Ti, each build timing every view with its grass
and without it (`MMORPG_PROFILE_VARIANTS='grass:;nograss:nograss'`, the frame renderer's `nograss`
review knob) in one process, alternating before and after builds, two rounds; median GPU ms of the
frame, mean of the runs. Other agents' builds loaded the machine (load average 15–50), so the CPU
times are not comparable and the GPU totals moved by 1–3 ms between processes; the in-process
difference is the grass's own cost.

| View | Low: GPU ms after / field's cost (cards' cost before) | Medium | High |
| --- | --- | --- | --- |
| `starter` | 4.6 / +0.5 (+0.5) | 7.5 / +0.2 (+0.9) | 10.2 / +0.4 (+1.5) |
| `southmeadow` | 4.4 / +0.5 (+0.4) | 7.2 / +0.5 (+2.5) | 11.2 / +0.3 (+2.7) |
| `outpost-gate` | 4.2 / −1.0 (+0.2) | 9.9 / +0.6 (−0.2) | 13.8 / +0.6 (+0.9) |
| `stillwater-shore` | 6.4 / +0.5 (+0.5) | 16.7 / +1.4 (+0.4) | 20.0 / +0.3 (+0.3) |
| `eastdown` | 2.2 / −0.5 (−0.0) | 4.0 / −0.3 (−0.1) | 7.6 / +1.1 (−0.0) |

The field's placement pass takes 0.2–1.0 ms of that and its blades about as much in the main pass;
the cards it replaces cost up to 2.7 ms in Southmeadow. A grass tile (128 m, 16,641 lattice samples)
builds in about 1 ms natively, one a frame while moving (`grass-field-stream`).
