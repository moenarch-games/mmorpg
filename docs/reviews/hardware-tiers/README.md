# Greyhaven on hardware tiers

The [December rebenchmark](#december-rebenchmark-1469) uses the merged December performance changes and the corrected frame-rate metric. The December 1 measurements below record the earlier hardware-tier review.

## December 1 review (#1381)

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

## December rebenchmark (#1469)

Measured December 3, 2026 on merged main `b6ab81a4fcf2c1f38af9f54697661065c9ab9eff`. The builds include the WebGL animal and grass batching, WebGPU page layout reduction, character-screen warm-up, picking and frame-map changes, viewer-first and area-based streaming, the picker and Wasm startup split, render-engine culling and instance uploads, held unit and animal poses, and the Outpost roof shader update. The Ranger art review ([#1457](https://github.com/moenarch-games/mmorpg/pull/1457)) and playtest diagnostics ([#1496](https://github.com/moenarch-games/mmorpg/issues/1496)) were pending at this source revision.

### Machine and inputs

| Input | Value |
| --- | --- |
| Host | Ryzen 7 5700X, 16 logical CPUs, 30 GiB RAM, Ubuntu 26.04.1, Linux 7.0.0-44 |
| GPU | GeForce RTX 3060 Ti (GA104, 8 GiB, PCI ID `10de:2489`), NVIDIA 595.99.02 |
| Browser | Playwright 1.64.1, full Chromium 156.0.8078.4 in new headless mode. The primary browser pair shares ANGLE GL/EGL and the WebGPU/Vulkan flags. Chromium reported GPU compositing enabled, ANGLE named the RTX 3060 Ti, and the WebGPU adapter reported NVIDIA Ampere. |
| Native | Release test, rustc 1.100.1, `x86_64-unknown-linux-gnu`, wgpu 30.0.1 on Vulkan with hardware timestamps |
| Resolution and quality | 1920×1080 at DPR 1 and render scale 1.0, preset and world detail `medium`, LOD bias 1.5. Shadows used each renderer's own medium profile. The WebGL and WebGPU drawing buffers and the native test target were all 1920×1080. |
| Build inputs | Bun 1.4.5, frozen `web/bun.lock` SHA-256 `b6da0f894fc520c64d8db0a2bd700b98f99fc8193ceaffc06f63ee4b3f2a9295`. Locked `Cargo.lock` SHA-256 `32c9667c253ebac52cb529f35ebb7a97aac11459937cd05dff1a63c27b826eed`. render-engine `c2b5d475`, physics-engine `94f40c8a`, game-server `3a0d9279`. |
| Asset fingerprint | Production `web/dist/asset-cache.json` SHA-256 `ea1d2e0f4751fa65bc697890ca22f76095c1ebda714387ee4c4e3a42155928e3`, covering 2,640 cached paths. Bundle export-ref hashes below identify the fetched inputs. |
| Conventions | Resolved policy source revision `d3f519264c4de4f086d19a1c704de47fba37c5a4`. |

<details>
<summary>Rolling asset export identities</summary>

Verify the built manifest against the fingerprint above. `scripts/fetch-bundles.sh` follows rolling releases, so acquiring these tags again can produce different art. Each line gives the release tag and the SHA-256 digest of its local `export.ref.json`.

```text
climbing-kit              9a6558033dfcce086c65dd28c19ed8d8080e8722b5a244ad8a726e8405ff87a3
combat-sounds             a2ff2e05ceedd9210d835603e85403debf959c2b4960869bc323ae57960cb33b
crag-kit                  b8eccc78d6923d6a200475cdc12f05e24561a76b059ea552d197aec208c07b46
discoveries               3cca1c87e4035fe1feeba6b1dff9c866f269ef0f259ce27820cd3acce56769c0
fortress-kit              4300fea0b21ef457c7cf921f6a500ef726f8b7e4685ee40bba93d8d03a9d8602
gatherables               10770c3efe68110785d76dca9aeb2650f842cada60eef4d9bda54801ed328916
greyhaven-ambient-animals f44e3b251b4f6d908c1dca0c3304262e6e79f994959dad2223ee5dfc7938fe5e
greyhaven-farm-animals    09023b9bb2bd157617d34a0280e28aad35bd3cd1646279845c435386eb079c8d
greyhaven-inn-v1          d5892be0f49797e7ffbfe236d0f70ba5a7e307aaf148846fd8d4324e2b0f1745
greyhaven-marshal-house   4e28861acba939e269d763526a3c5487a8282597a7c9f2d331b73da42d34466e
greyhaven-meadow          736c1e5e68e9cabd3ea8c7a950645706c55e0ca15011cfa8c4adbb9e3183be54
greyhaven-nature          cde75ea7933313674a384d6ff4d6161788108bad158ce617872f6948c05f701b
greyhaven-terrain         0fab90e06932f982549bb750c68f8f8c31079a60c847cf448173ee2038612976
greyhaven-wildlife        2b96df5fd43502699c5d700afdacb663aa8c86cc315a77a9819c08f7a4c10e56
hair-kit                  0c7aa8269366fff36174b6e620d003c911d015e298d5ed38ccea2b91a5550045
humanoid-body-female      2b4c6c3e0cd930d30efd3b7fc3ccf8b4e263a5ce3bf1f90fe3ddb6e7e8f8b565
humanoid-body-male        bd4bdac508e0d32a0ac7db73e6879f14b53f33317bc09ef9168e6a01200e0ce0
humanoid-clothing         dc5edb348514845869b41b74ccc924b84da031122a322d79834c0072d5525d89
humanoid-equipment        7185213d8e663abf1e2d58bd207570300500db63e7b432adeec211afb9ea61f6
humanoid-ranger-female    75441a96182d4b78494287c86b20dec10d648278ada8676d15546df242732293
humanoid-ranger-male      9cf0a8fb2be8f1c609920f7cb9b343443003a3e8405835e35a9ea68644dab821
limestone-rocks           8d631130b1ca442b6565992361b5d97f6613c1f959a7ee9ed3f51d08dff2ac6a
monuments                 932ca4fb19d6a11a7183dd43e1d0fde170c8f21a0dce9f3939dd4ffb32bcd6d3
outpost-kit               7a3e9dc90d870041bad08746d9b61d82ce789604cbb3b7ab58823304334da097
redbrand-kit              67d3f6d07b33c6bf8d05547a904ce9ec30fcb72737ace0b67533f497e2801c81
river-stones              ae51ab3c8158eec4394d51e44aba8ebff3dcbd79d1d553e5e4dfdfcf9fb10538
sandstone-kit             b23074f3dc512730fe090d8ca2470fa730f2f443695186bbc4e5f7e7f00abb02
settlement-props          3549cb5f643fecb67e6a9b0c1c577db55858ba8ca1a1712357b331b82e971dbb
shrine-kit                937bdededa7906965c29defdd65b99e48bf75b71d4ea8f43d45d9ac5fd7e7761
spell-effects             1a4dd286947a311736458c568b691c436dee1d61f9836b064355ff4d5af94e7b
strike-effects            980d802fa309ec4820f617ff795046e6f2f244dcb43c6c534e7a200603fadd5b
textured-hair-kit         34d089ab530e8b2d724229824f7bd73ccf92025f43c5902597641f7705923c08
wolf-den                  3816efa817d913eb8265ede73e9d5479b7dcdd72331650e8417d8c4c6c934fae
```

</details>

### Scope

The common browser routes use the live Greyhaven local host and the default Warden at the Outpost. They cover idle, a hold-W camera drag, and the existing `woods`, `hub`, `lake` and `vale` cameras. Those fixed cameras are shared with `outpost_frame_time`. The native harness renders a Ranger at the starter camera, those four fixed views, and the plaza populated with the selected synthetic crowd size. Its serial loop waits for GPU completion and omits the window, compositor, network, player input and live combat.

The checked-in `arcanist-pack` browser combat review uses the WebGL 2 renderer. It pulls the Wolfrun pack and presses Tab/1/2/3. Native synthetic crowds render 16 and 64 players and exercise each class. Browser crowds, WebGPU combat, and moving or fighting in a native window have no equivalent runs in these harnesses. The desktop session was locked, so the real-window 60 fps target remains unverified. The machine exposed only the 3060 Ti. The GTX 1660-class 1080p/60 and Radeon 680M-class 720p/30 runs are still open.

These are client measurements. The durable host and its integrated #1449 and #1476 changes have separate [capacity results](../capacity/README.md) under [#1359](https://github.com/moenarch-games/mmorpg/issues/1359).

### Browser, 1080p

Two paired repeats with matching startup, camera order and six-second input clock. One-minute load averages at start and end were 1.4→2.8 and 2.8→2.7 for WebGL 2, and 2.3→1.5 and 1.3→1.4 for WebGPU. The GPU was idle before each repeat. A previous pair with a Playwright round trip before each 33 ms sleep stretched the drag to roughly 20 seconds on WebGL 2 and 9 seconds on WebGPU. The table uses the version that schedules input on the same clock. The sample can still include later frames if Chromium delays the readout, so the rate uses the span actually observed. One WebGL 2 repeat traced the drag.

The shared EGL plus native Vulkan launch used hardware rasterization. The WebGL 2 drag trace recorded 311 `SoftwareRenderer::SwapBuffers` and 310 `GLES2::ReadPixels` events. Chromium's GPU-compositing feature flag alone did not identify this path. These figures measure browser frame production under this headless launch. The windowed desktop and its scanout remain unmeasured.

A separate WebGL 2 control used plain ANGLE GL/EGL with the standard profiler journey. Its completed drag trace recorded 1,147 `SkiaOutputSurfaceImplOnGpu::SwapBuffers` events over 21.66 s, or 52.9 compositor swaps per second across the observed intervals. It recorded zero software swaps and zero GLES2 readbacks. GPU composition was verified for this control. The later key-to-motion sample stalled reading Playwright's frame data, so the control ended after capturing the drag trace. A full control report, matched GPU-composited WebGPU run, and software rasterization measurements remain open.

The CPU column is time spent inside the page's animation callbacks on the main thread. The second timing column measures WebGL 2's GPU queries or WebGPU's render-engine build and issue CPU time, sampled every 125 ms. The latter is a subset of the callback time. WebGPU exposes no GPU timestamp distribution through this profiler. CPU and GPU triplets are p50 / p95 / p99 averaged across the two repetitions. The draw column uses WebGL 2's mean submission counts including multi-draw entries, and WebGPU's sampled median main-plus-shadow counts and CPU-submitted triangles.

| Backend and scenario | FPS, two repeats | Frames / span s, two repeats | Callback CPU ms | GL GPU / WebGPU renderer CPU ms | Draws / triangles |
| --- | ---: | ---: | ---: | ---: | ---: |
| WebGL 2 idle | 41.8, 43.0 | 280 / 6.70, 284 / 6.60 | 12.3 / 15.3 / 16.6 | 11.3 / 12.9 / 13.8 | 8,464 / 3.99 M |
| WebGL 2 move-rotate | 35.7, 34.7 | 325 / 9.12, 323 / 9.30 | 14.5 / 19.4 / 34.5 | 11.8 / 14.6 / 15.8 | 8,147 / 3.92 M |
| WebGL 2 woods | 43.0, 39.6 | 325 / 7.57, 377 / 9.52 | 10.4 / 13.1 / 15.3 | 11.3 / 12.4 / 13.0 | 2,876 / 4.50 M |
| WebGL 2 hub | 43.1, 41.6 | 309 / 7.17, 311 / 7.48 | 11.6 / 14.4 / 15.9 | 11.2 / 12.3 / 13.3 | 4,552 / 4.30 M |
| WebGL 2 lake | 47.2, 45.0 | 339 / 7.18, 333 / 7.40 | 9.1 / 11.9 / 13.7 | 10.2 / 11.4 / 12.4 | 2,506 / 3.43 M |
| WebGL 2 overview | 39.2, 38.1 | 294 / 7.50, 284 / 7.45 | 12.4 / 15.6 / 17.0 | 13.6 / 14.5 / 15.3 | 4,178 / 3.66 M |
| WebGL 2 combat (12 units) | 42.9, 42.5 | 359 / 8.37, 356 / 8.38 | 10.8 / 14.0 / 15.2 | 11.1 / 12.0 / 12.9 | 3,195 / 5.39 M |
| WebGPU idle | 60.0, 60.0 | 352 / 5.87, 352 / 5.87 | 6.2 / 7.4 / 8.2 | 3.7 / 4.6 / 5.3 | 1,430 / 3.44 M |
| WebGPU move-rotate | 59.5, 59.5 | 349 / 5.87, 349 / 5.87 | 6.3 / 8.8 / 12.6 | 4.3 / 8.8 / 82.0 | 1,312 / 3.18 M |
| WebGPU woods | 60.0, 60.0 | 352 / 5.87, 352 / 5.87 | 5.3 / 6.3 / 7.3 | 3.0 / 3.5 / 3.9 | 666 / 3.25 M |
| WebGPU hub | 60.0, 60.0 | 352 / 5.87, 352 / 5.87 | 6.2 / 7.0 / 7.8 | 3.4 / 4.0 / 4.2 | 1,178 / 2.97 M |
| WebGPU lake | 60.0, 60.0 | 360 / 6.00, 352 / 5.87 | 5.5 / 6.4 / 7.3 | 2.8 / 3.6 / 4.3 | 422 / 1.95 M |
| WebGPU overview | 60.0, 60.0 | 352 / 5.87, 352 / 5.87 | 5.9 / 7.5 / 8.2 | 4.0 / 4.7 / 6.0 | 1,213 / 2.19 M |

WebGL 2 spent 6.8–7.7 ms p50 in idle main-opaque GPU work and recorded 2.1 s of renderer-main synchronous GPU waits during the traced drag. WebGPU had two long animation frames in each repeat and reached 82 ms for a sampled render build and issue during movement. Its idle CPU profiles still spend time preparing the frame, culling, and writing instance data. WebGL 2 recorded seven long animation frames per repeat, including combat. End-of-run V8 heap used was 308–459 MiB for WebGL 2 and 60–67 MiB for WebGPU. Whole-card sampled peaks were 1,344–1,353 MiB and 1,327 MiB respectively, including the idle desktop.

### Browser entry, 1080p

Two paired repeats per policy, with frame profiling off. Each starts in a fresh browser context and reloads the same page after entry, reusing its service worker and cache. Immediate means the harness presses Enter as soon as it observes the button enabled. The actual click follows the enabled mark by 0.37–1.38 s. Warmed means the harness waits for the entry area's art and the WebGL 2 view prebuild, or WebGPU's completed picker warm-up. The table uses application marks for navigation and click timing. The extra wait is the harness's measured waiting period between observing the enabled button and attempting Enter.

| Backend, entry policy, visit | Enter enabled from navigation (s) | Added wait on picker (s) | Click to first frame (s) | Navigation to first frame (s) | Long tasks, picker checkpoint to first frame (count / worst ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| WebGL 2 immediate, cold | 3.54–3.59 | 0 | 2.61–2.71 | 6.55–6.78 | 9–10 / 562–583 |
| WebGL 2 immediate, reload | 2.46–2.50 | 0 | 1.63–1.64 | 5.48–5.52 | 9 / 775–784 |
| WebGL 2 warmed, cold | 3.51–3.57 | 6.35–6.63 | 1.38–1.58 | 11.85–12.20 | 19–23 / 536–817 |
| WebGL 2 warmed, reload | 2.31–2.63 | 4.03–4.80 | 1.20–1.23 | 9.02–9.42 | 20–22 / 498–518 |
| WebGPU immediate, cold | 4.09–4.15 | 0 | 4.76–4.77 | 9.52–9.56 | 31–32 / 344–582 |
| WebGPU immediate, reload | 2.36–2.37 | 0 | 4.70–4.74 | 7.52–7.61 | 26–28 / 563–582 |
| WebGPU warmed, cold | 4.15–4.21 | 8.81–8.82 | 0.65 | 14.16–14.23 | 28–29 / 269–270 |
| WebGPU warmed, reload | 2.36–3.29 | 8.54–8.67 | 0.58–0.59 | 12.18–12.91 | 26–27 / 556–580 |

On cold visits, the first visible character appeared at 1.74–1.86 s on WebGL 2 and 2.03–2.08 s on WebGPU. Before the picker checkpoint the longest tasks were 433–506 ms on WebGL 2 and 697–738 ms on WebGPU. Warmed WebGPU gave the shorter click-to-world pause, while an immediate WebGL 2 entry got from navigation to the first world frame sooner. A cache-warm reload still pays WebGPU's scene preparation and uploads. The rendering module identified terrain-layer preparation as its largest warm-up slice, about 498 ms in both timed gameplay repeats.

| Completed local server bodies, decimal MB | Art at picker | Art by first frame | Art after 8 s of play | Other after 8 s |
| --- | ---: | ---: | ---: | ---: |
| WebGL 2 immediate, cold | 37.74–55.17 | 98.89–99.15 | 130.63 | 24.72 |
| WebGL 2 warmed, cold | 59.61–60.87 | 130.15 | 130.63 | 24.72 |
| WebGPU immediate, cold | 20.16 | 47.87–48.39 | 98.77 | 38.39 |
| WebGPU warmed, cold | 20.16 | 47.81–48.05 | 98.77 | 38.39 |
| WebGL 2 cache-warm reloads | 0 | 0 | 0 | 18.45 |
| WebGPU cache-warm reloads | 0 | 0 | 0 | 1.32 |

The local server ran without throttling or content compression. Its counters measure completed payloads that reached the server's HTTP path, including requests from the service worker. Headers and cache hits contribute zero body bytes. The eight-second WebGPU checkpoint had no pending unit art in any visit. These entry results cover the default Outpost spawn only.

### Native Vulkan offscreen, 1080p

Two release runs, each with 240 samples per view and the first 40 removed. Each percentile is the mean of the two per-run percentiles. The serial rate is frames divided by the sum of their measured serial times, before the harness's timestamp readback. The CPU column measures presentation composition. The serial frame also includes render preparation, command submission and waiting for the GPU. Draws, triangles and upload bytes are render-engine's final sample of main and shadow passes, with triangles counted for CPU-submitted draws.

| View | Serial frame p50 / p95 / p99 ms | CPU presentation p50 / p95 / p99 ms | GPU p50 / p95 / p99 ms | Serial rates, fps | Draws / triangles | Upload per frame |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Starter | 6.57 / 6.90 / 8.48 | 1.10 / 1.17 / 1.23 | 3.03 / 3.13 / 3.22 | 152, 150 | 1,627 / 3.09 M | 0.38 MB |
| Woods | 8.82 / 9.30 / 10.27 | 1.08 / 1.23 / 1.36 | 5.59 / 5.67 / 5.75 | 113, 115 | 815 / 3.40 M | 0.36 MB |
| Hub | 7.39 / 7.74 / 8.31 | 1.08 / 1.19 / 1.38 | 4.19 / 4.39 / 4.42 | 136, 135 | 1,371 / 3.13 M | 0.37 MB |
| Lake | 9.55 / 10.11 / 11.57 | 1.09 / 1.26 / 1.71 | 6.30 / 6.52 / 6.62 | 106, 106 | 467 / 2.00 M | 0.34 MB |
| Vale | 7.91 / 8.30 / 8.94 | 1.09 / 1.20 / 1.27 | 4.28 / 4.33 / 4.33 | 129, 128 | 1,251 / 2.28 M | 0.38 MB |
| Plaza, 64 players | 8.85 / 10.23 / 12.44 | 1.92 / 2.30 / 2.94 | 3.92 / 4.14 / 4.16 | 112, 110 | 1,853 / 4.38 M | 0.74 MB |
| Plaza, 16 players (one standalone run) | 7.27 / 8.36 / 10.48 | 1.45 / 1.80 / 2.27 | 3.33 / 3.56 / 3.64 | 134 | 1,907 / 2.61 M | 0.48 MB |

Every sustained offscreen view fits the 16.67 ms frame budget at p99 in both repetitions. Offscreen process peak RSS was 3.50 GiB. The whole GPU peaked at 1,577 MiB, including the idle desktop's 266 MiB. The first hub frame took 5.67–5.72 s, including the initial presentation and upload. The render-engine world uploaded about 759 MB during that first view. Switching to the 64-player plaza for the first time took 643–649 ms for its first frame, while the other later views took 11–17 ms. These timings start inside the harness, after adapter and renderer creation.

### Existing performance checks

- The 1440×900 WebGL 2 runtime check passed all ceilings and had no regression warnings against `.performance/browser-baseline.json`. Over-span rates were 43.1 fps idle, 41.0 move-rotate, 46.5 hub and 47.5 overview. This is the default ANGLE Vulkan launch. Its move trace recorded 1,022 software compositor swaps and 1,021 synchronous `GLES2::ReadPixels` calls, despite Chromium reporting GPU compositing enabled. The baseline uses Chromium 159, so its values are a budget comparison across browser versions.
- The native runtime ceilings passed. Greyhaven tick p95 was 0.77 / 2.40 / 5.60 ms at 16 / 64 / 256 players, and 256-player publication p95 was 8.96 ms. This run checked absolute ceilings. No native CI baseline was supplied.
- The deterministic work contract passed all 55 operations. The work and runtime checks used the existing budget files.
- The graphics smoke suite passed all 11 tests, covering default and opt-in entry, WebGPU move and pick, context and device recovery, fallback, picker warming and streamed art.

### LOD coverage and backend decision

The medium-quality capture covers the usual renderers' LOD choices at the four timed cameras. The WebGPU woods smoke test passed with fine authored tree and rock geometry held back. It checked the request for a fine level, confirmed that coarse glTF was already in use, then confirmed that the renderer read one of the held files after release and kept drawing. The separate WebGL 2 review captured `stag`, `meadow-hillside`, and `eastdown-landmarks` from the existing 1440×900 review poses with no page errors. Those are visual samples. Transition distances across presets, exhaustive per-asset LOD parity, and the pending dressed Ranger LOD remain unmeasured here.

WebGL 2 stays the default under Atlas 6.3.i1382-3. The steady headless numbers favor WebGPU, while immediate entry remains slower and the full windowed comparison and backend coverage are still open. Earlier measurements were taken on different revisions and browser configurations. These runs give present-build rates, without an estimate obtained by adding individual PR gains.

### Reproduce the December runs

Build the source revision above with the fetched inputs listed here. Use the paired profiler from this change with that production build. Compile the native test before starting the quiet-window timings. Run the profilers one at a time, reverse the backend order in the next repetition, and record load and GPU utilization. For a lower-tier run keep the hardware and driver in the report and use that tier's actual target size.

```bash
scripts/fetch-bundles.sh
(cd web && bun run build)
sha256sum Cargo.lock web/bun.lock web/dist/asset-cache.json
uv run --with 'playwright==1.64.1' python -m playwright install chromium
cargo test --release -p mmorpg-client --lib --locked outpost_frame_time --no-run

out=artifacts/greyhaven-december-1469
mkdir -p "$out"
MMORPG_PROFILE_SIZE=1920x1080 MMORPG_PROFILE_QUALITY=medium \
  cargo test --release -p mmorpg-client --lib --locked outpost_frame_time -- --ignored --nocapture > "$out/native.log" 2>&1
MMORPG_PROFILE_SIZE=1920x1080 MMORPG_PROFILE_QUALITY=medium MMORPG_PROFILE_VIEW=crowd MMORPG_PROFILE_CROWD=16 \
  cargo test --release -p mmorpg-client --lib --locked outpost_frame_time -- --ignored --nocapture > "$out/native-crowd16.log" 2>&1
uv run --with 'playwright==1.64.1' python scripts/profile-browser.py --seconds 6 --no-sweep \
  --renderer webgl2 --combat --angle gl-egl --quality medium --size 1920x1080 --out "$out/webgl2.json"
uv run --with 'playwright==1.64.1' python scripts/profile-browser.py --seconds 6 --no-sweep \
  --renderer webgpu --angle gl-egl --quality medium --size 1920x1080 --out "$out/webgpu.json"
uv run --with 'playwright==1.64.1' python scripts/profile-browser.py --seconds 6 --no-sweep \
  --angle gl-egl --quality medium --size 1920x1080 --trace "$out/egl-compositor-control-trace" \
  --out "$out/egl-compositor-control.json"
for policy in immediate warmed; do
  for renderer in webgl2 webgpu; do
    uv run --with 'playwright==1.64.1' python scripts/profile-browser.py \
      --renderer "$renderer" --entry "$policy" --angle gl-egl --quality medium --size 1920x1080 \
      --out "$out/$renderer-$policy.json"
  done
done
uv run --with 'playwright==1.64.1' python scripts/smoke-graphics-backends.py
uv run --with 'playwright==1.64.1' scripts/review-shots.py --gpu --channel chromium --quality medium \
  --only stag --only meadow-hillside --only eastdown-landmarks --out "$out/named-review"
uv run --with 'playwright==1.64.1' python scripts/profile-browser.py --no-sweep \
  --budgets .performance/runtime.json --baseline .performance/browser-baseline.json \
  --out "$out/browser-runtime.json" --trace "$out/vulkan-trace"
python3 scripts/runtime_budget.py native --out "$out/native-runtime.json"
coding-tooling performance work --root . --json > "$out/work.json"
```

Read `fps` (the rate over the frames' own span since #1422; these reports called it `fpsOverSpan`) and the renderer string in `display`: a software renderer stops the script, and a laptop may pick its integrated GPU. On a machine without ANGLE's Vulkan or EGL paths run `--headed` on its display. Record the load average (the report does) and keep other GPU work off the machine: both moved these numbers by up to 2×.
