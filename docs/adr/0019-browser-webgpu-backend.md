# The browser draws Greyhaven on WebGPU beside its WebGL 2 client

Status: implemented for #1382 as an opt-in backend (`?renderer=auto` or `?renderer=webgpu`); WebGL 2 stays the default until the [gaps](../BROWSER_CLIENT.md#graphics-backends) are closed, which the owner decided to invest in (Atlas 6.3.i1382, 6.3.i1382-3).

## Context

The browser client draws through three.js on WebGL 2, lit by render-engine's three.js port. #1291 showed that the native client's frames (zone presentation and render-engine on wgpu) run in a browser on WebGPU at about half the main-thread time of the three.js client at the starter camera, but as a measurement page with its own zone and no input, interface or network. render-engine provides the two reusable pieces a page needs for a second backend: `render-engine-web` (device, canvas surface, frame loop, device-loss recovery) and `selectBackend` (WebGPU first, WebGL 2 otherwise, with each backend's reason when neither starts). render-engine's wgpu renderer does not run on wgpu's WebGL 2 backend, so a WebGL 2 fallback has to be the three.js client.

## Decision

**Two backends, one page.** The page keeps one of each concern: its zone source (local host or WebTransport), input, camera, interface, sound and saves do not know which backend draws. `mmorpg-webgpu` exports the native client's presentation (`mmorpg_client::graphics::page`: `Presentation`, `WorldScene` and the frame renderer as a `render-engine-web` app) to the page. The page hands it each projection its source decoded (re-encoded whole by `mmorpg-wasm`'s `ProjectionStore`, since the two are separate modules), the camera it computed and the viewer's presentation choices, and asks it what is under the pointer. Nothing in it decides gameplay, and it never reads the zone.

**The selected backend draws the character screen (#1484).** WebGPU draws the shared picker stage and its fitted player. The three.js client starts on WebGL 2 for the default, fallback and unsupported worlds (the arena, review scenarios and the Depths). So the WebGPU canvas sits behind the page's canvas, which keeps the pointer and goes see-through while the WebGPU world draws. A world drawn on WebGPU fetches, builds and draws none of its three.js art: only the scene's data (surfaces, rooms, areas), which the camera and the interface read.

**Selection.** `?renderer=` names the preference; `web/src/render-backend.ts` maps it to `selectBackend`'s order:

| Preference | Tries | When WebGPU cannot start or stops for good |
| --- | --- | --- |
| `webgl2` (the default) | WebGL 2 | not applicable: the module is never fetched |
| `auto` | WebGPU, then WebGL 2 | continues on WebGL 2, in the world when the viewer is in it; the reason is kept for the debug report |
| `webgpu` | WebGPU | asks, with Retry and Play with WebGL 2 |

A lost WebGPU device is recovered by `render-engine-web` onto a new one, and the world uploads again from the CPU-side presentation, with a status line meanwhile. A lost WebGL context is restored by three.js; when it does not come back the page says so and offers a reload.

**Assets are fetched, not embedded.** The spike embedded every bundle file in its module (341 MB). `mmorpg-client`'s `fetched-bundles` feature makes `build.rs` list each bundle file by its path under the site instead; the page fetches them (the same files the three.js client reads, cached by the service worker) and hands them over. The module is 18 MB.

**Art readiness follows each entry (#1470, #1480).** `build.rs` lists each entry's glTF, buffers and textures in `bundled::Art`. The spell effects' bundle and sprites are essential. The renderer asks for each optional entry through the existing file queue as a projection or camera needs it. The selected character's figure has priority, and projected units appear in their own art (Atlas 6.2.i1470). For static objects, entry prioritizes nearby placements in front of the camera. The renderer draws an object's own coarsest authored level first and retains its immutable meshes and materials as finer levels arrive. The native client uses the same importers with the fetched bundles available locally. The streamed-art test withholds files to check that each dependency is requested before it is read.

**Staged rollout.** The default stays `webgl2`. WebGPU becomes the default (`DEFAULT_RENDERER = "auto"`) once the gaps listed in the browser guide are closed and the owner accepts the result on real hardware; nothing else changes then.

## Consequences

- The browser has two presentations of Greyhaven: three.js code in `web/src/world/` and the native client's in Rust. Rules both must agree on already live in `mmorpg-presentation` and `mmorpg-client-model`; a presentation change now shows in the browser through either path, and a native presentation defect is a browser defect on WebGPU.
- The character screen prepares the selected location in slices. The WebGPU module can reuse the scenery worker's terrain grids, weights and scene identity. The page's texture worker converts requested character and ground textures. Entry and the WebGPU picker share the main thread and fitted player caches. [Cold-entry timings and matched views](../PRESENTATION_WORKLOADS.md#static-webgpu-art-by-area-and-detail-level-1480).
- Every piece of unit art has two states in the native presentation, at hand or not, and every cache of it must keep only whole results. A new reader of an optional bundle that forgets to ask first panics on the page; `tests/presentation/streamed_art.rs` runs the presentation as such a page and fails the same way.
- `wasm-bindgen` moves to 0.2.130, the version `render-engine-web` requires; the `maps` dependency moves with it, because CI builds it with the CLI at this repository's locked version.
- `mmorpg-webgpu-spike`, the measurement page of #1291, first stayed beside this backend. It was removed once its question was answered (owner decision 2026-12-28, #2024); `scripts/profile-browser.py --renderer webgpu` measures the shipped world. The spike's numbers stay in [PRESENTATION_WORKLOADS.md](../PRESENTATION_WORKLOADS.md).

## Alternatives not taken

- **three.js's WebGPU renderer.** It would need render-engine's lighting ported a third time (TSL), and would not reuse the native presentation, which is what #1291 measured.
- **render-engine on wgpu's WebGL 2 backend as the fallback.** It cannot run there (storage buffers, compute, cube-array and multisampled depth textures; render-engine's `docs/webgl2-fallback.md`).
- **One module for the zone host and the renderer.** Every WebGL 2 visitor would download the renderer; the projection hand-over would be free, but it costs about a tenth of a millisecond a tick as it is.
- **Embedding the assets** as the spike did: a 341 MB module nobody could load.
