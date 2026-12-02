# Greyhaven on hardware tiers (#1381)

Benchmark of Greyhaven gameplay in the browser and the native client on the one GPU machine the project has, against the issue's provisional targets. Measured 2026-12-01 on `main` at 9406b135 plus this PR's measurement additions. Every number is advisory (PRINCIPLE-015): no gate, budget, setting or gameplay was changed.

| Tier (provisional target) | Browser | Native |
| --- | --- | --- |
| RTX 3060 Ti class, 1920×1080 at 60 fps | **Measured: misses.** On ANGLE's OpenGL ES path, which composites on the GPU as a desktop browser does: 52–58 fps in six of seven scenarios, 43 over the whole Vale; CPU frame p95 12–25 ms. Headless ANGLE on Vulkan (software compositing): 30–38 fps. | **Measured (offscreen, serial harness): meets it except the crowd.** Frame p50 11–14 ms, p95 15–20 ms in five views; 23 ms (43 fps) with 64 players. |
| GTX 1660 class, 1920×1080 at 60 fps | **Not measured** (no such GPU). Extrapolated GPU time alone is 1.3–3× the budget: would miss. | **Not measured.** Extrapolated GPU time fits in the hub, Vale and starter views, is borderline in the woods and lake, misses in the crowd. |
| Radeon 680M class, 1280×720 at 30 fps | **Not measured** (no such GPU). Extrapolated GPU time 27–56 ms: at risk. | **Not measured.** Extrapolated GPU time 9–33 ms: plausible, crowd marginal. |

The extrapolations are spec-ratio arithmetic on the 3060 Ti's GPU timer values ([Lower tiers](#lower-tiers-not-measured)), not measurements, and say nothing of the CPUs those machines pair with. The issue's acceptance for the two lower tiers stays open until someone runs the commands under [Reproduce](#reproduce) on such hardware.

## Machine and method

| | |
| --- | --- |
| GPU | NVIDIA GeForce RTX 3060 Ti (GA104 LHR, 8 GB), driver 595.99.02, max graphics clock 2100 MHz |
| CPU / memory | AMD Ryzen 7 5700X (8 cores, 16 threads), 30 GB |
| OS | Ubuntu 26.04.1, Linux 7.0.0-44, GNOME on Wayland |
| Browser | Playwright Chromium 159.0.8154.6, new headless. ANGLE on Vulkan 1.4.329 (`--angle vulkan`, the script's default; renderer `ANGLE (NVIDIA, Vulkan 1.4.329 (NVIDIA NVIDIA GeForce RTX 3060 Ti (0x00002489)), NVIDIA)`) and ANGLE on OpenGL ES 3.2 through EGL (`--angle gl-egl`; renderer `ANGLE (NVIDIA Corporation, NVIDIA GeForce RTX 3060 Ti/PCIe/SSE2, OpenGL ES 3.2)`) |
| Native | wgpu `Vulkan` backend, adapter `NVIDIA GeForce RTX 3060 Ti`, driver `NVIDIA` 595.99.02, GPU timestamps available; release build of `mmorpg-client`'s `outpost_frame_time` |
| Browser settings | the defaults: render resolution `balanced` (pixel-ratio cap 1.5), render scale 100 % (no dynamic resolution), world detail `medium`; device pixel ratio 1, so the drawing buffer is the viewport |
| Native settings | the renderer's only configuration: 4 sun cascades to 160 m with staggered far cascades, clustered lights 16×9×24, GPU particles on; offscreen `Rgba8UnormSrgb` target, 240 frames per view, the first 40 left out of the statistics |

Scenes, all from existing viewpoints: **dense woods** (`woods` debug viewpoint), **outpost** (`hub`, the Outpost hub), **water** (`lake`, Stillwater's western shore), **overview** (`vale`), the browser's **idle** (third-person at spawn), **move-rotate** (W held while the mouse turns the camera), and **combat**: in the browser the `arcanist-pack` review scenario (a level 8 Arcanist pulls the Wolfrun wolf pack and casts Tab/1/2/3 for 8 s; 11–12 projected units), natively the `crowd` view (64 players of every class on the plaza, the projection's unit cap). Loading is the browser's startup marks and the native first frame of each view.

Other agents shared the machine. Runs started only when the 1-minute load average was under 3 and the GPU under 15 % busy (`nvidia-smi` sampled every second beside each run), and the load at each run's start and end is given; runs that overlapped another process's builds or GPU smoke tests are left out and listed under [Caveats](#caveats).

## Browser

**Frame rate.** `profile-browser.py`'s `fps` divides the frames recorded by the requested seconds, but a recording lasts longer than that whenever the page's main thread delays the probe's `evaluate`: on the OpenGL ES path the 8 s lake recording spanned 23 s of `requestAnimationFrame` time and reported 150 fps. The tables give the frames over their own rAF span (then `fpsOverSpan`, here recomputed from the reports' rAF intervals) and the reported value beside it. Since #1422 the report's `fps` is the rate over the span, the old value is gone, and the runtime budgets' fps floors and `browser-baseline.json` are measured with it.

1920×1080, ANGLE on OpenGL ES (`--angle gl-egl --size 1920x1080`, load 2.5 → 13.3; the last two scenarios ran as another agent's build started):

| Scenario | fps (span) | fps (reported) | CPU frame p50 / p95 / p99 ms | render phase p50 | simulation p50 | GPU p50 / p95 ms | main-opaque GPU p50 | WebGL draws / frame |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 57.4 | 73.0 | 13.0 / 16.8 / 18.8 | 8.5 | 1.0 | 10.5 / 11.8 | 6.8 | 13,842 |
| move-rotate | 53.1 | 118.0 | 13.5 / 18.8 / 22.8 | 8.5 | 1.6 | 10.5 / 12.9 | 6.7 | 8,164 |
| dense-woods | 58.1 | 69.8 | 9.1 / 11.9 / 13.6 | 4.8 | 1.7 | 11.2 / 12.2 | 7.8 | 4,221 |
| dense-hub (outpost) | 52.2 | 107.2 | 15.1 / 21.0 / 25.6 | 9.8 | 1.4 | 11.5 / 14.8 | 7.8 | 6,075 |
| western-lake (water) | 51.9 | 150.0 | 12.5 / 18.8 / 23.2 | 6.7 | 1.8 | 9.9 / 13.6 | 6.1 | 2,426 |
| overview | 43.4 | 114.1 | 18.6 / 24.7 / 28.6 | 12.1 | 2.1 | 14.2 / 17.4 | 9.5 | 5,868 |
| combat | 56.1 | 84.8 | 10.7 / 17.4 / 19.6 | 6.0 | 2.1 | 11.2 / 12.4 | 7.7 | 4,578 |

1920×1080, ANGLE on Vulkan (`--size 1920x1080`, load 1.8 → 5.7):

| Scenario | fps (span) | fps (reported) | CPU frame p50 / p95 / p99 ms | render phase p50 | simulation p50 | GPU p50 / p95 ms | main-opaque GPU p50 | WebGL draws / frame |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 35.9 | 39.2 | 14.6 / 17.8 / 22.1 | 8.8 | 1.8 | 14.0 / 16.5 | 9.6 | 11,968 |
| move-rotate | 30.2 | 38.0 | 16.5 / 24.5 / 33.2 | 9.7 | 2.2 | 15.2 / 19.7 | 10.0 | 9,425 |
| dense-woods | 36.0 | 42.5 | 12.2 / 16.5 / 22.3 | 6.4 | 2.0 | 12.6 / 14.8 | 8.7 | 3,419 |
| dense-hub (outpost) | 34.1 | 45.2 | 14.2 / 19.4 / 21.1 | 8.0 | 2.0 | 12.8 / 14.9 | 8.3 | 5,287 |
| western-lake (water) | 38.4 | 51.4 | 10.6 / 14.1 / 17.0 | 5.2 | 2.0 | 11.3 / 13.2 | 7.4 | 2,687 |
| overview | 35.0 | 45.9 | 14.4 / 17.7 / 21.7 | 8.7 | 2.0 | 13.4 / 15.4 | 9.0 | 5,294 |
| combat | 34.6 | 43.4 | 13.8 / 19.1 / 21.0 | 6.8 | 2.3 | 12.5 / 14.3 | 8.8 | 4,119 |

1280×720, ANGLE on Vulkan (`--size 1280x720`, load 4.7 → 4.8):

| Scenario | fps (span) | fps (reported) | CPU frame p50 / p95 / p99 ms | render phase p50 | simulation p50 | GPU p50 / p95 ms | main-opaque GPU p50 | WebGL draws / frame |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 43.1 | 48.4 | 14.0 / 18.2 / 19.8 | 9.0 | 1.4 | 11.6 / 13.3 | 7.6 | 12,739 |
| move-rotate | 39.3 | 57.4 | 14.6 / 22.0 / 30.7 | 9.0 | 1.7 | 11.3 / 16.8 | 6.9 | 9,101 |
| dense-woods | 47.0 | 58.6 | 10.2 / 16.8 / 20.2 | 5.6 | 1.7 | 10.4 / 12.5 | 7.1 | 3,602 |
| dense-hub (outpost) | 48.2 | 67.9 | 10.8 / 13.7 / 16.3 | 6.4 | 1.7 | 10.1 / 11.9 | 6.5 | 5,628 |
| western-lake (water) | 49.5 | 75.4 | 9.0 / 12.0 / 16.3 | 4.6 | 1.7 | 9.0 / 12.5 | 5.8 | 2,652 |
| overview | 48.2 | 69.6 | 11.3 / 14.0 / 14.9 | 7.0 | 1.2 | 10.8 / 12.0 | 7.4 | 5,287 |
| combat | 49.7 | 63.5 | 10.6 / 14.8 / 18.4 | 5.8 | 2.0 | 9.4 / 11.3 | 6.3 | 4,626 |

CPU frame is the page's main-thread time per frame (`?profile`), GPU the sum of the `EXT_disjoint_timer_query_webgl2` passes. WebGL draws count every `WEBGL_multi_draw` entry; three's own calls per frame are about 600 (idle: 453 main opaque, 170 in the sun cascades). Keyboard to first moved frame: p50 40–42 ms, p95 44–56 ms at 1080p (46 / 69 ms at 720p on Vulkan).

A second Vulkan run at 1080p with the fill test and the sweep (load 2.6 → 2.9) gave 33–43 fps over the span (idle 33.1, move-rotate 35.8, dense-woods 37.2, dense-hub 40.5, western-lake 42.6, overview 40.2): run to run the same scenario moves by up to 18 %. Its sweep of idle and overview:

| Viewport × pixel ratio (drawing buffer) | idle fps (span) | idle CPU / GPU p50 ms | overview fps (span) | overview CPU / GPU p50 ms |
| --- | ---: | ---: | ---: | ---: |
| 1280×720 × 1 | 32.7 | 14.7 / 10.7 | 38.8 | 15.3 / 13.2 |
| 1920×1080 × 1 | 27.5 | 15.8 / 14.4 | 34.8 | 14.7 / 14.3 |
| 1920×1080 × 2 (3840×2160) | 16.9 | 18.5 / 18.2 | 18.0 | 13.7 / 19.8 |
| 2560×1440 × 2 (5120×2880) | 13.6 | 18.8 / 26.8 | 15.2 | 15.4 / 27.4 |

Its fill test drew idle, move-rotate, dense-woods and dense-hub again at pixel ratio 0.5 (960×540, a quarter of the pixels): the whole GPU frame fell only to 0.69–0.88× (idle 15.1 → 10.5 ms, dense-hub 11.8 → 10.4 ms). Per label, terrain, the kits, grass and the remaining opaque draws fell to 0.45–0.6× (partly fill-bound); the nature's leaves and depth pass, the units and the sun cascades held at 0.9–1.3× (vertex- or draw-bound, the cascades being the control).


**Loading** (1080p run; the 720p run matches within 1.5 s): the WASM module is ready at 0.3 s, the character selection at 2.0 s, Enter World enabled at 2.9 s; the static scene is built at 9.4 s and the streamed art settled at 9.9 s. After Enter World the zone joins in 0.3 s and the first world frame follows 2.1 s after the click. The `arcanist-pack` scenario, which skips selection, shows its HUD after 9.4–11.2 s.

**Memory** after the scenarios: V8 heap 176–212 MB used of 236–282 MB; three holds 827–834 geometries, 702–721 textures and 119–131 programs (the combat scenario 364 / 428 / 113). The browser processes peaked at 1.26–1.47 GB resident (the largest process, by `/usr/bin/time`). The whole card used at most 1.87 GB (720p) and 2.19 GB (1080p) including the desktop's ~0.25 GB; the GPU process's own share is not visible to the page.

## Native

`MMORPG_PROFILE_SIZE=1920x1080` (load 3.5 → 5.2):

| View | frame p50 / p95 / p99 ms | first frame ms | render p50 | prepare p50 | encode p50 | GPU p50 / p95 ms | lit_opaque | shadow |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| hub (outpost) | 11.2 / 14.5 / 16.9 | 5138 | 9.2 | 1.2 | 0.4 | 5.0 / 5.2 | 2.95 | 1.23 |
| woods | 12.2 / 15.3 / 16.3 | 18 | 10.4 | 1.3 | 0.3 | 6.7 / 6.8 | 4.52 | 1.24 |
| vale (overview) | 11.7 / 15.3 / 16.0 | 19 | 9.7 | 1.3 | 0.4 | 5.0 / 5.0 | 3.31 | 0.75 |
| lake (water) | 13.9 / 19.5 / 22.5 | 20 | 11.6 | 1.6 | 0.4 | 6.8 / 7.1 | 3.75 | 1.15 |
| starter | 11.3 / 17.7 / 23.5 | 15 | 9.2 | 1.6 | 0.5 | 3.5 / 4.4 | 1.60 | 1.08 |
| crowd (64 players) | 23.4 / 27.0 / 28.4 | 628 | 18.0 | 2.9 | 1.1 | 8.1 / 9.3 | 4.64 | 2.24 |

`MMORPG_PROFILE_SIZE=1280x720` (load 2.2 → 3.5):

| View | frame p50 / p95 / p99 ms | first frame ms | render p50 | prepare p50 | encode p50 | GPU p50 / p95 ms | lit_opaque | shadow |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| hub (outpost) | 11.0 / 13.2 / 14.9 | 5165 | 8.8 | 1.3 | 0.5 | 4.3 / 5.0 | 2.32 | 1.32 |
| woods | 10.8 / 12.6 / 14.2 | 20 | 8.8 | 1.3 | 0.3 | 5.1 / 5.2 | 3.12 | 1.25 |
| vale (overview) | 9.6 / 11.6 / 14.9 | 19 | 7.7 | 1.2 | 0.3 | 3.7 / 3.9 | 2.20 | 0.76 |
| lake (water) | 9.8 / 11.3 / 12.4 | 18 | 8.0 | 1.3 | 0.2 | 4.6 / 4.8 | 2.29 | 1.14 |
| starter | 10.7 / 14.8 / 25.0 | 15 | 8.5 | 1.5 | 0.6 | 2.9 / 4.0 | 1.11 | 1.07 |
| crowd (64 players) | 19.8 / 25.6 / 29.0 | 577 | 15.1 | 2.4 | 0.9 | 6.9 / 11.1 | 3.41 | 2.39 |

The harness poses, submits and waits for every frame, so CPU and GPU never overlap: its frame time is their sum, an upper bound on the windowed client's. `render` is render-engine's `prepare` and `encode`, submission and the wait for the GPU; `frame − render` is `Presentation::frame` (about 2 ms, 5 ms with the crowd). Particles on the lake cost 0.5 ms (720p) and 1.0 ms (1080p) of GPU time. **Loading:** the first view's first frame takes 5.1 s (pipeline creation and the world's uploads), a new view's first frame under 21 ms, the crowd's first frame 0.6 s (64 new characters' meshes and textures). **Memory:** the test process peaked at 6.96 GB resident; it holds two zone simulations, two presentations and the scenery, so this is the harness, not the client. The card used at most 1.66 GB (720p) and 1.72 GB (1080p) in all, desktop included.

## Bottlenecks

1. **Browser, CPU main thread.** At 1080p the CPU frame p50 is 9–19 ms and its p95 12–25 ms on either ANGLE path: the 60 fps budget is spent before the GPU matters, and it is what keeps the GPU-composited path under 60 fps. Most of it is three's render call (render phase 5–10 ms p50); the V8 profile of the idle view gives 44 % to `(program)` (the browser's own WebGL command work under ANGLE) and 31 % inclusive to the renderer's `render`, against 1.4–2.3 ms for the simulation. The move-rotate trace keeps the renderer main thread 98.6 % busy (the GPU process 41 %, the compositor 44 %). Idle and move-rotate draw 9–13 thousand multi-draw entries a frame, mostly grass and the Outpost's kits; they are the slowest scenarios on the CPU. Minor GC takes 135 ms over the 8 s trace.
2. **Browser, GPU: geometry and issue, then fill.** The GPU p50 grows only 1.2–1.35× from 720p to 1080p (2.25× the pixels), and a quarter of the pixels removes only 12–31 % of it (fill test above). The main opaque pass is two thirds of the GPU frame; its timer span includes 1.3–3 ms (`issueP50`) in which the main thread was still issuing its commands, so part of the browser's GPU time is the CPU bottleneck again. Of what remains, terrain, the Outpost kits and grass scale with pixels; the woods' leaves, their depth pass and the units do not. Lowering the resolution, the cheapest lever for a weak GPU, therefore buys less than the pixel count suggests.
3. **Browser, headless compositing (a measurement artefact).** On ANGLE's Vulkan path the median `requestAnimationFrame` interval is 33.3 ms in most 1080p scenarios even where both the CPU and the GPU take under 16.7 ms: frames alternate between one and two vsync intervals. That path composites in software and reads every frame back on the page's main thread (#1113), a synchronous wait the CPU phases do not show. On ANGLE's OpenGL ES path, which composites on the GPU, the same build holds a 16.7 ms median and 52–58 fps where the Vulkan path gives 30–38. The players' browsers composite on the GPU, so the OpenGL ES figures are the nearer estimate; the runtime budgets and their baseline are measured on the Vulkan path.
4. **Native, unit presentation and submission with many characters.** The crowd doubles the frame (11 → 23 ms at 1080p) while its GPU time grows by 3 ms: `Presentation::frame` takes 5 ms and `render` beyond `prepare`, `encode` and the GPU's own time takes about 6 ms (skinning palettes and uploads for 64 characters, submission and the wait). The other views are not bound by anything on this card: about 6 ms of the 11 ms frame is CPU.
5. **Native, GPU in general.** 3.5–8 ms at 1080p; the lit opaque pass is 45–65 % of it and the shadows 0.75–2.2 ms. Nothing here is close to the budget on this card.

The GPU timer values are an upper bound on this card's full-clock cost: the GPU was at most half busy and its graphics clock sampled between 210 and 1935 MHz while the browser ran (the driver lowers it when the GPU idles between frames). A GPU-bound lower tier would run at its boost clock; this card mostly did not.

## Lower tiers (not measured)

No Radeon 680M or GTX 1660 class machine was available, and none was approximated by under-clocking or by resolution: the 3060 Ti cannot stand in for a slower GPU without root access to lock its clocks, and that would still not reproduce an integrated GPU's shared memory or another driver. The ratios below are **extrapolation from public specifications, not measurements**:

| GPU | FP32 throughput | Memory bandwidth | Slowdown applied to the 3060 Ti's GPU ms |
| --- | ---: | ---: | ---: |
| RTX 3060 Ti | 16.2 TFLOPS | 448 GB/s | 1 |
| GTX 1660 | 5.0 TFLOPS | 192 GB/s | 2.2–3.2× |
| Radeon 680M (12 CU, shared LPDDR5-6400) | 3.4–3.7 TFLOPS | ~100 GB/s shared | 3.0–4.8× |

The lower bound of each range is the bandwidth ratio and typical game results, the upper the raw throughput ratio.

| Target | Measured GPU p50 on the 3060 Ti | Extrapolated GPU p50 | Budget |
| --- | --- | --- | --- |
| 680M, browser 720p, 30 fps | 9.0–11.6 ms | 27–56 ms | 33.3 ms: at risk in every scenario |
| 680M, native 720p, 30 fps | 2.9–6.9 ms | 9–33 ms | 33.3 ms: plausible, crowd marginal |
| 1660, browser 1080p, 60 fps | 9.9–15.2 ms | 22–49 ms | 16.7 ms: misses |
| 1660, native 1080p, 60 fps | 3.5–8.1 ms | 8–26 ms | 16.7 ms: hub, vale and starter fit; woods, lake and crowd borderline or over |

The CPU side is not extrapolated: the browser's main thread already takes 11–17 ms p50 on a desktop Ryzen 7 5700X, and a 680M laptop's Ryzen 6000 CPU at its power limit is slower per thread, so the browser 720p/30 target depends on its CPU as much as its GPU.

## Caveats

- Both browser paths are headless on Linux. A desktop browser composites on the GPU, as the OpenGL ES path does, and on Windows draws through ANGLE on Direct3D 11, which was not measured.
- Discarded runs: the 1440×900 run at the budgets' size, with the fill test and the sweep (another agent's build raised the load from 2.6 to 24 during its second half; its first scenarios, reported idle 39.8 fps against `browser-baseline.json`'s 40.5, agree with the baseline), a first pair of 720p/1080p runs at load 13–22, a 1080p run whose last four scenarios overlapped another process's GPU smoke test at 100 % use and 5 GB, and a first native pair at load 15–25 (its 1080p frames came out faster than its 720p ones). The OpenGL ES run's overview and combat ran while the load rose to 13; its overview figure is likely pessimistic.
- The browser has no crowd: its local host is single player, and the online path needs a zone host and many clients. The native crowd stands still; no native combat effects are drawn.
- The native harness is offscreen and serial; the windowed client's swapchain, vsync pacing, CPU/GPU overlap, input and egui interface were not measured, nor its load time from launch.

## Reproduce

```sh
scripts/fetch-bundles.sh && (cd web && bun run build)
uv run --with playwright python scripts/profile-browser.py --seconds 8 --no-sweep --combat --angle gl-egl --size 1920x1080 --out artifacts/tiers/browser-1080-gles.json
uv run --with playwright python scripts/profile-browser.py --seconds 8 --no-sweep --combat --size 1920x1080 --out artifacts/tiers/browser-1080.json
uv run --with playwright python scripts/profile-browser.py --seconds 8 --no-sweep --combat --size 1280x720 --out artifacts/tiers/browser-720.json
uv run --with playwright python scripts/profile-browser.py --seconds 8 --fill-test --size 1920x1080 --out artifacts/tiers/browser-1080-fill.json
MMORPG_PROFILE_SIZE=1920x1080 cargo test --release -p mmorpg-client --lib --locked outpost_frame_time -- --ignored --nocapture
MMORPG_PROFILE_SIZE=1280x720 cargo test --release -p mmorpg-client --lib --locked outpost_frame_time -- --ignored --nocapture
```

Read `fps` (the rate over the frames' own span since #1422; these reports called it `fpsOverSpan`) and the renderer string in `display`: a software renderer stops the script, and a laptop may pick its integrated GPU. On a machine without ANGLE's Vulkan or EGL paths run `--headed` on its display. Record the load average (the report does) and keep other GPU work off the machine: both moved these numbers by up to 2×.
