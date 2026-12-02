# The browser draws Greyhaven on WebGPU beside its WebGL 2 client

Status: implemented for #1382 as an opt-in backend (`?renderer=auto` or `?renderer=webgpu`); WebGL 2 stays the default until the [gaps](../BROWSER_CLIENT.md#graphics-backends) are closed, which the owner decided to invest in (Atlas 6.3.i1382, 6.3.i1382-3).

## Context

The browser client draws through three.js on WebGL 2, lit by render-engine's three.js port. #1291 showed that the native client's frames (zone presentation and render-engine on wgpu) run in a browser on WebGPU at about half the main-thread time of the three.js client at the starter camera, but as a measurement page with its own zone and no input, interface or network. render-engine provides the two reusable pieces a page needs for a second backend: `render-engine-web` (device, canvas surface, frame loop, device-loss recovery) and `selectBackend` (WebGPU first, WebGL 2 otherwise, with each backend's reason when neither starts). render-engine's wgpu renderer does not run on wgpu's WebGL 2 backend, so a WebGL 2 fallback has to be the three.js client.

## Decision

**Two backends, one page.** The page keeps one of each concern: its zone source (local host or WebTransport), input, camera, interface, sound and saves do not know which backend draws. `mmorpg-webgpu` exports the native client's presentation (`mmorpg_client::graphics::page`: `Presentation`, `WorldScene` and the frame renderer as a `render-engine-web` app) to the page. The page hands it each projection its source decoded (re-encoded whole by `mmorpg-wasm`'s `ProjectionStore`, since the two are separate modules), the camera it computed and the viewer's presentation choices, and asks it what is under the pointer. Nothing in it decides gameplay, and it never reads the zone.

**WebGL 2 always starts.** The three.js client draws the character screen and every world the WebGPU module does not carry (the arena, review scenarios, the Depths), and is what a failed WebGPU world falls back to, in place. So the WebGPU canvas sits behind the page's canvas, which keeps the pointer and goes see-through while the WebGPU world draws. A world drawn on WebGPU fetches, builds and draws none of its three.js art: only the scene's data (surfaces, rooms, areas), which the camera and the interface read.

**Selection.** `?renderer=` names the preference; `web/src/render-backend.ts` maps it to `selectBackend`'s order:

| Preference | Tries | When WebGPU cannot start or stops for good |
| --- | --- | --- |
| `webgl2` (the default) | WebGL 2 | not applicable: the module is never fetched |
| `auto` | WebGPU, then WebGL 2 | continues on WebGL 2, in the world when the viewer is in it; the reason is kept for the debug report |
| `webgpu` | WebGPU | asks, with Retry and Play with WebGL 2 |

A lost WebGPU device is recovered by `render-engine-web` onto a new one, and the world uploads again from the CPU-side presentation, with a status line meanwhile. A lost WebGL context is restored by three.js; when it does not come back the page says so and offers a reload.

**Assets are fetched, not embedded.** The spike embedded every bundle file in its module (341 MB). `mmorpg-client`'s `fetched-bundles` feature makes `build.rs` list each bundle file by its path under the site instead; the page fetches them (the same files the three.js client reads, cached by the service worker) and hands them over. The module is 18 MB.

**Unit art is fetched when it is shown (#1470, Atlas 6.3.i1470).** `build.rs` marks each bundle essential or optional (`bundled::Art`). The static world's bundles are essential: the page hands all their files over before a world is entered. The bundles of unit art (figures, outfit variants, garments, hair, the faction kit, beasts, animals) are optional: the presentation asks for an entry's files when a projection shows a unit that needs them (`Files::ready`), the page fetches exactly those, and until they arrive the unit is not drawn: no procedural model stands in for it (owner decision, Atlas 6.2.i1470), and an entered world is held back for the viewer's own figure. A cache of decoded art keeps a result only when every file it needed was at hand (`bundled::attempt`), so a look that missed a file is tried again instead of being remembered wrong. A build that holds its files (the native client, tests) answers every such question with yes and draws as before; `bundled::withhold` makes a test thread act as a page with nothing handed over, where reading a file before asking for it panics as it would in the browser.

**Staged rollout.** The default stays `webgl2`. WebGPU becomes the default (`DEFAULT_RENDERER = "auto"`) once the gaps listed in the browser guide are closed and the owner accepts the result on real hardware; nothing else changes then.

## Consequences

- The browser has two presentations of Greyhaven: three.js code in `web/src/world/` and the native client's in Rust. Rules both must agree on already live in `mmorpg-presentation` and `mmorpg-client-model`; a presentation change now shows in the browser through either path, and a native presentation defect is a browser defect on WebGPU.
- The WebGPU world loads the whole static world before entry and builds its scene on the main thread, where the three.js client streams by area. Since #1455 the building, decoding and uploading happen on the character screen (Atlas 6.3.i1455); since #1470 the units' art, about three quarters of the 290 MB the world used to fetch whole, is fetched only as units are shown. The static world's art (about 70 MB) is still fetched whole, and art is still decoded on the main thread when it arrives.
- Every piece of unit art has two states in the native presentation, at hand or not, and every cache of it must keep only whole results. A new reader of an optional bundle that forgets to ask first panics on the page; `tests/presentation/streamed_art.rs` runs the presentation as such a page and fails the same way.
- `wasm-bindgen` moves to 0.2.130, the version `render-engine-web` requires; the `maps` dependency moves with it, because CI builds it with the CLI at this repository's locked version.
- `mmorpg-webgpu-spike` remains the measurement page of #1291, still embedding its files.

## Alternatives not taken

- **three.js's WebGPU renderer.** It would need render-engine's lighting ported a third time (TSL), and would not reuse the native presentation, which is what #1291 measured.
- **render-engine on wgpu's WebGL 2 backend as the fallback.** It cannot run there (storage buffers, compute, cube-array and multisampled depth textures; render-engine's `docs/webgl2-fallback.md`).
- **One module for the zone host and the renderer.** Every WebGL 2 visitor would download the renderer; the projection hand-over would be free, but it costs about a tenth of a millisecond a tick as it is.
- **Embedding the assets** as the spike does: a 341 MB module nobody could load.
