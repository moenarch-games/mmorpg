#!/usr/bin/env python3
# /// script
# dependencies = ["playwright"]
# ///
"""The browser's graphics backends in real Chromium on the host GPU (#1382).

Serves the production bundle (`web/dist`) and enters Greyhaven on the local zone host under each
renderer preference (`?renderer=`), with and without a WebGPU adapter:

- forced WebGL 2 draws with the three.js client and never loads the WebGPU module;
- forced WebGPU draws with `mmorpg-webgpu`: the character walks, a click selects a unit through
  the native picking, and a lost device is recovered onto a new one;
- `auto` takes WebGPU where the browser gives an adapter and falls back to WebGL 2, keeping the
  reason, where it gives none;
- forced WebGPU without an adapter asks, and Play with WebGL 2 enters the world on WebGL 2;
- a lost and restored WebGL context draws again;
- left on the character screen, the WebGPU world is prepared there and Enter World waits for none
  of it (#1455);
- the WebGPU world is entered on the static world's files alone: with the units' art held back on
  the network no figure is drawn, a failed file is asked for again, and released they are drawn
  in their own art (#1470).

Each test saves a screenshot, and `summary.json` holds every test's graphics report (backend,
attempts, the WebGPU world's draws and frame times) in `artifacts/graphics-backends/`.

Prerequisites: `scripts/fetch-bundles.sh`, `(cd web && bun run build)`, Playwright for Python
and a GPU Chromium can reach through Vulkan. Run from the repository root:
    uv run --with playwright scripts/smoke-graphics-backends.py
Hosted CI runners have no GPU: this is run on a GPU machine, like `scripts/smoke-browser.py`
for a result (AGENTS.md).
"""
from __future__ import annotations

import functools
import http.server
import json
import re
import threading
import time
import unittest
from pathlib import Path

from playwright.sync_api import TimeoutError as PlaywrightTimeout, expect, sync_playwright

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "web" / "dist"
ARTIFACTS = ROOT / "artifacts" / "graphics-backends"
# WebGL 2 through ANGLE on the host's Vulkan driver, as the review and profile scripts launch it.
WEBGL_ARGS = ["--enable-gpu", "--use-angle=vulkan", "--ignore-gpu-blocklist"]
# The same with Chromium's WebGPU on that driver, as render-engine's browser scripts launch it:
# without these a headless Chromium has `navigator.gpu` but gives no adapter.
WEBGPU_ARGS = [*WEBGL_ARGS, "--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU", "--use-vulkan=native"]
# Fetching the WebGPU world's bundle files and building and uploading its zone, in seconds.
ENTRY_SECONDS = 180
GRAPHICS = "window.__valeDebug.graphics()"


class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/mmorpg/"):
            self.path = self.path[len("/mmorpg"):]
        super().do_GET()

    def log_message(self, *_args):
        pass


class GraphicsBackends(unittest.TestCase):
    summary: dict[str, object] = {}

    @classmethod
    def setUpClass(cls):
        if not (DIST / "index.html").is_file():
            raise unittest.SkipTest("web/dist is not built: run (cd web && bun run build)")
        ARTIFACTS.mkdir(parents=True, exist_ok=True)
        cls.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=str(DIST)))
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        cls.url = f"http://127.0.0.1:{cls.server.server_port}/mmorpg/"
        cls.playwright = sync_playwright().start()

    @classmethod
    def tearDownClass(cls):
        cls.playwright.stop()
        cls.server.shutdown()
        cls.server.server_close()
        (ARTIFACTS / "summary.json").write_text(json.dumps(cls.summary, indent=2) + "\n")

    def open(self, renderer: str | None, webgpu: bool, service_worker: bool = True, before_navigation=None):
        """A page at `?debug&renderer=`, in a Chromium with or without a WebGPU adapter. Without the
        service worker every request is the page's own, which a test can hold back or fail."""
        browser = self.playwright.chromium.launch(args=WEBGPU_ARGS if webgpu else WEBGL_ARGS)
        self.addCleanup(browser.close)
        page = browser.new_page(viewport={"width": 1280, "height": 720}, service_workers="allow" if service_worker else "block")
        self.errors: list[str] = []
        page.on("pageerror", lambda error: self.errors.append(str(error)))
        self.requests: list[str] = []
        page.on("request", lambda request: self.requests.append(request.url))
        if before_navigation:
            before_navigation(page)
        page.goto(self.url + "?debug" + (f"&renderer={renderer}" if renderer else ""))
        return page

    def enter(self, page):
        button = page.get_by_role("button", name=re.compile("^Enter World"))
        expect(button).to_be_enabled(timeout=ENTRY_SECONDS * 1000)
        button.click()
        expect(page.locator("#character-select")).to_be_hidden(timeout=ENTRY_SECONDS * 1000)
        expect(page.locator(".hud")).to_be_visible()
        page.locator("#world").focus()

    def frames(self, page, count=30):
        page.evaluate("""count => new Promise(resolve => {
          function next() { if (--count <= 0) resolve(); else requestAnimationFrame(next); }
          requestAnimationFrame(next);
        })""", count)

    def finish(self, page, name):
        """The test's screenshot and report; a page error fails it."""
        self.frames(page)
        page.screenshot(path=str(ARTIFACTS / f"{name}.png"))
        report = page.evaluate(GRAPHICS)
        self.summary[name] = report
        self.assertEqual(self.errors, [], "The page raised no errors")
        return report

    def position(self, page):
        page.wait_for_function("window.__valeDebug.projection() !== null")
        return page.evaluate("(() => { const p = window.__valeDebug.projection(); return p.entities.find(e => e.kind === 'player' && e.id === p.viewerId).position; })()")

    def walk(self, page):
        """W runs the character forward: the zone moves it, whatever draws it."""
        start = self.position(page)
        page.keyboard.down("KeyW")
        self.frames(page, 60)
        page.keyboard.up("KeyW")
        self.frames(page, 10)
        moved = self.position(page)
        self.assertGreater(abs(moved[0] - start[0]) + abs(moved[2] - start[2]), 100, "The character ran forward")

    def webgl_pixels(self, page):
        """How many different colours the page canvas's middle row holds: a drawn world has many."""
        return page.evaluate("""() => {
          const canvas = document.querySelector('#world');
          const copy = document.createElement('canvas');
          copy.width = canvas.width; copy.height = 1;
          const context = copy.getContext('2d');
          return new Promise(resolve => requestAnimationFrame(() => {
            context.drawImage(canvas, 0, Math.floor(canvas.height / 2), canvas.width, 1, 0, 0, canvas.width, 1);
            const data = context.getImageData(0, 0, canvas.width, 1).data;
            const colours = new Set();
            for (let i = 0; i < data.length; i += 4) colours.add((data[i] << 16) | (data[i + 1] << 8) | data[i + 2]);
            resolve(colours.size);
          }));
        }""")

    def test_forced_webgl2_draws_with_three_and_never_loads_webgpu(self):
        page = self.open("webgl2", webgpu=True)
        self.enter(page)
        self.walk(page)
        report = self.finish(page, "forced-webgl2")
        self.assertEqual((report["preference"], report["backend"]), ("webgl2", "webgl2"))
        self.assertIsNone(report["gpu"])
        self.assertEqual(page.locator("canvas.world-gpu").count(), 0)
        self.assertFalse(any("mmorpg_webgpu" in url for url in self.requests), "The WebGPU module was not fetched")
        self.assertGreater(self.webgl_pixels(page), 32, "three.js drew the world on the page canvas")

    def test_default_address_is_the_staged_webgl2(self):
        page = self.open(None, webgpu=True)
        self.enter(page)
        report = self.finish(page, "default")
        self.assertEqual((report["preference"], report["backend"]), ("webgl2", "webgl2"))

    def test_forced_webgpu_draws_walks_selects_and_recovers_a_lost_device(self):
        page = self.open("webgpu", webgpu=True)
        self.enter(page)
        page.wait_for_function(f"{GRAPHICS}.worldState === 'drawing'", timeout=ENTRY_SECONDS * 1000)
        self.walk(page)
        report = self.finish(page, "forced-webgpu")
        self.assertEqual((report["preference"], report["backend"], report["attempts"]), ("webgpu", "webgpu", []))
        self.assertEqual(report["bundles"]["loaded"], report["bundles"]["total"])
        self.assertGreater(report["gpu"]["frames"], 60)
        self.assertGreater(report["gpu"]["draws"], 100, "render-engine drew the world")
        self.assertEqual((report["gpu"]["frameErrors"], report["gpu"]["gpuErrors"]), (0, 0))
        # The page's own canvas keeps the pointer and shows nothing over the WebGPU canvas.
        self.assertEqual(page.locator("#world").evaluate("canvas => getComputedStyle(canvas).opacity"), "0")
        expect(page.locator("canvas.world-gpu")).to_be_visible()

        # A click on a presented unit selects it through the WebGPU world's picking, as the zone confirms.
        # The nearest NPCs first; one indoors is hidden by its walls from this camera, so the next is tried.
        npcs = page.evaluate("""() => {
          const projection = window.__valeDebug.projection();
          const own = projection.entities.find(entity => entity.kind === 'player' && entity.id === projection.viewerId).position;
          return projection.entities.filter(entity => entity.kind === 'npc')
            .map(npc => ({ id: npc.id, at: npc.position.map(value => value / 100), away: Math.hypot(npc.position[0] - own[0], npc.position[2] - own[2]) }))
            .sort((a, b) => a.away - b.away).slice(0, 8);
        }""")
        self.assertTrue(npcs, "NPCs stand near the entry")
        selected = None
        for npc in npcs:
            page.evaluate("([x, y, z]) => window.__valeDebug.flyToPose([x + 3, y + 2.2, z + 3], [x, y + 1, z])", npc["at"])
            self.frames(page, 20)
            page.mouse.click(640, 360)
            try:
                page.wait_for_function(
                    "id => { const target = window.__valeDebug.worldSource().latestProjection().viewer.target; return target?.kind === 'npc' && target.id === id; }",
                    arg=npc["id"], timeout=2_500)
            except PlaywrightTimeout:
                continue
            selected = npc["id"]
            break
        self.assertIsNotNone(selected, "A click on a presented NPC selects it")
        page.screenshot(path=str(ARTIFACTS / "forced-webgpu-selected.png"))
        page.evaluate("window.__valeDebug.follow()")

        # A lost device: the status line shows, a new device uploads the world and draws it again.
        self.assertTrue(page.evaluate("window.__valeDebug.loseGraphicsDevice()"))
        expect(page.locator(".graphics-notice")).to_contain_text("Restoring", timeout=5_000)
        page.wait_for_function(f"{GRAPHICS}.gpu.generation === 2 && {GRAPHICS}.worldState === 'drawing'", timeout=ENTRY_SECONDS * 1000)
        expect(page.locator(".graphics-notice")).to_be_hidden()
        recovered = self.finish(page, "forced-webgpu-recovered")
        self.assertEqual((recovered["backend"], recovered["gpu"]["frameErrors"], recovered["gpu"]["gpuErrors"]), ("webgpu", 0, 0))
        self.assertGreater(recovered["gpu"]["frames"], report["gpu"]["frames"])

    def test_auto_takes_webgpu_where_the_browser_has_an_adapter(self):
        page = self.open("auto", webgpu=True)
        self.enter(page)
        page.wait_for_function(f"{GRAPHICS}.worldState === 'drawing'", timeout=ENTRY_SECONDS * 1000)
        report = self.finish(page, "auto-webgpu")
        self.assertEqual((report["preference"], report["backend"], report["attempts"]), ("auto", "webgpu", []))

    def test_webgpu_picker_and_creator_without_webgl(self):
        world_wasm = []

        def without_webgl(page):
            page.route("**/assets/mmorpg_wasm_bg-*.wasm", lambda route: world_wasm.append(route))
            page.add_init_script("""(() => {
                performance.setResourceTimingBufferSize(4000);
                const get = HTMLCanvasElement.prototype.getContext;
                window.webglContextsAsked = 0;
                HTMLCanvasElement.prototype.getContext = function(kind, ...args) {
                    if (kind === "webgl2" || kind === "webgl") { window.webglContextsAsked++; return null; }
                    return get.call(this, kind, ...args);
                };
            })()""")

        page = self.open("webgpu", webgpu=True, service_worker=False, before_navigation=without_webgl)
        page.wait_for_function("performance.getEntriesByName('vale:character-shown', 'mark').length === 1",
                               timeout=ENTRY_SECONDS * 1000)
        expect(page.locator("#enter-world")).to_be_disabled()
        self.assertEqual(page.evaluate("window.webglContextsAsked"), 0)
        self.assertFalse(any(re.search(r"/assets/(three-|renderer-|page-presentation-|quaternius-units-)", url)
                             for url in self.requests), "Cold picker fetched a three.js presentation chunk")
        self.finish(page, "webgpu-picker")
        page.locator("#rotate-right").click()
        expect(page.locator("#preview-surface")).not_to_have_attribute("aria-valuenow", "0")
        page.locator("#reset-rotation").click()
        page.locator("#create-character").click()
        page.locator('label:has(input[name="characterClass"][value="ranger"])').click()
        page.locator("#creation-next").click()
        page.locator('label:has(input[name="characterSex"][value="female"])').click()
        page.locator('[data-creator-tab="face"]').click()
        expect(page.locator("#face-close-up")).to_have_attribute("aria-pressed", "true")
        page.locator("#creator-random").click()
        page.wait_for_function("window.__valeDebug.selectionStage().outfit", timeout=ENTRY_SECONDS * 1000)
        self.finish(page, "webgpu-creator-face")
        page.locator("#creator-undo").click()
        page.locator("#cancel-character-creation").click()
        if page.locator("#creation-discard-confirm").is_visible():
            page.locator("#creation-discard-confirm").click()
        self.assertEqual(len(world_wasm), 1, "The picker can edit a character while the simulation download is held")
        world_wasm[0].continue_()
        self.enter(page)
        loads_after_figure = page.evaluate(r"""() => {
            const figure = performance.getEntriesByName('vale:character-shown', 'mark')[0];
            const after = pattern => performance.getEntriesByType('resource')
                .filter(entry => pattern.test(entry.name))
                .map(entry => Boolean(figure && entry.startTime >= figure.startTime));
            return [after(/\/assets\/nature-.*\.json$/), after(/\/assets\/mmorpg_wasm_bg-.*\.wasm$/)];
        }""")
        self.assertEqual(loads_after_figure, [[True], [True]], "Nature and world Wasm each load once after the figure")
        page.wait_for_function(f"{GRAPHICS}.worldState === 'drawing'", timeout=ENTRY_SECONDS * 1000)
        self.assertEqual(page.evaluate("window.webglContextsAsked"), 0)
        self.assertEqual(self.errors, [])

    def test_the_character_screen_prepares_the_webgpu_world(self):
        """The warm-up (#1455): left on the character screen, the page builds, decodes and uploads the
        zone, and Enter World then waits for none of it."""
        page = self.open("webgpu", webgpu=True)
        button = page.get_by_role("button", name=re.compile("^Enter World"))
        expect(button).to_be_enabled(timeout=ENTRY_SECONDS * 1000)
        page.wait_for_function(f"{GRAPHICS}.gpu.entry.warm.state === 2", timeout=ENTRY_SECONDS * 1000)
        warm = page.evaluate(f"{GRAPHICS}.gpu.entry.warm")
        self.assertGreater(warm["pieces"], 10, "The warm-up ran in pieces")
        clicked = time.monotonic()
        button.click()
        page.wait_for_function(f"{GRAPHICS}.worldState === 'drawing'", timeout=ENTRY_SECONDS * 1000)
        waited = time.monotonic() - clicked
        report = self.finish(page, "webgpu-warmed-entry")
        entry = report["gpu"]["entry"]
        # The scene was the warm-up's: entering built none, and decoded and uploaded next to nothing.
        self.assertEqual(entry["sceneMs"], 0)
        self.assertLess(entry["presentationMs"] + entry["uploadBuildMs"] + entry["uploadMs"], 1000)
        self.summary["webgpu-warmed-entry"] = {**report, "enterWorldSeconds": round(waited, 2)}
        self.assertEqual((report["gpu"]["frameErrors"], report["gpu"]["gpuErrors"]), (0, 0))

    def test_webgpu_enters_on_the_static_world_and_takes_up_unit_art_as_it_arrives(self):
        """Streamed unit art (#1470): Enter World waits for the static world's files alone, and the world
        then for the viewer's own figure. With the units' files held back on the network no figure is
        drawn and none has a stand-in; one request fails, which ends the wait for the viewer's figure,
        and is asked for again; released, every unit is drawn in its own art."""
        page = self.open("webgpu", webgpu=True, service_worker=False)
        button = page.get_by_role("button", name=re.compile("^Enter World"))
        expect(button).to_be_enabled(timeout=ENTRY_SECONDS * 1000)
        essential = page.evaluate(f"{GRAPHICS}.bundles")
        self.assertEqual(essential["loaded"], essential["total"], "Enter World waited for the static world's files")
        # From here on the units' art is held back: the first file asked for fails, the others wait.
        hold = {"released": False, "victim": None, "held": []}

        def unit_art(route):
            url = route.request.url
            if hold["released"]:
                route.continue_()
            elif hold["victim"] in (None, url):
                hold["victim"] = url
                route.abort()
            else:
                hold["held"].append(route)

        page.route(re.compile(r"/(characters|scenery/greyhaven\.(wildlife|farm-animals|ambient-animals))/"), unit_art)
        button.click()
        # The static world is uploaded, but the world is not shown without the viewer's figure until
        # the page gives the failed file back.
        page.wait_for_function(f"{GRAPHICS}.bundles.unavailable > 0", timeout=ENTRY_SECONDS * 1000)
        page.wait_for_function(f"{GRAPHICS}.worldState === 'drawing'", timeout=ENTRY_SECONDS * 1000)
        waiting = self.finish(page, "webgpu-awaiting-art")
        self.assertGreater(waiting["gpu"]["pendingArt"], 0, "Units wait for their art, undrawn")
        self.assertLess(waiting["bundles"]["arrived"], waiting["bundles"]["asked"])
        self.assertGreater(waiting["gpu"]["draws"], 100, "The world is drawn meanwhile")
        self.walk(page)

        hold["released"] = True
        for route in hold["held"]:
            route.continue_()
        page.wait_for_function(f"{GRAPHICS}.gpu.pendingArt === 0", timeout=ENTRY_SECONDS * 1000)
        report = self.finish(page, "webgpu-streamed-art")
        self.assertGreaterEqual(report["bundles"]["unavailable"], 1, "The failed file was given back")
        page.wait_for_function(f"() => {{ const b = {GRAPHICS}.bundles; return b.arrived === b.asked - b.unavailable - b.cancelled; }}",
                               timeout=ENTRY_SECONDS * 1000)
        self.assertLess(report["bundles"]["essentialBytes"], report["bundles"]["bytes"])
        self.assertEqual((report["gpu"]["frameErrors"], report["gpu"]["gpuErrors"]), (0, 0))
        self.assertTrue(any(hold["victim"] == url for url in self.requests[self.requests.index(hold["victim"]) + 1:]),
                        "The failed file was requested again")

    def test_webgpu_enters_before_fine_nature_art_and_draws_it_when_released(self):
        """A missing detailed tree or rock never blocks entry. Its own coarse art draws while
        the camera in the woods requests the detailed geometry; the renderer takes it up on arrival."""
        bundle = "scenery/greyhaven.nature/"
        manifest = json.loads((DIST / bundle / "manifest.json").read_text())
        multiple = {asset["key"] for asset in manifest["assets"] if asset.get("variant") != "default"}
        fine = {bundle + asset["path"] for asset in manifest["assets"]
                if asset.get("variant") == "default" and asset["key"] in multiple}
        held = []
        released = False

        def intercept(route):
            path = route.request.url.split("/mmorpg/")[-1]
            if path in fine and not released:
                held.append((path, route))
            else:
                route.continue_()

        page = self.open("webgpu", webgpu=True, service_worker=False,
                         before_navigation=lambda page: page.route("**/scenery/greyhaven.nature/**", intercept))
        self.enter(page)
        self.assertEqual(page.evaluate(f"{GRAPHICS}.backend"), "webgpu")
        page.evaluate("window.__valeDebug.flyTo('woods')")
        for _ in range(ENTRY_SECONDS):
            if held:
                break
            page.wait_for_timeout(1000)
        self.assertTrue(held, "the woods requested a detailed level")
        before = set(page.evaluate("window.__valeDebug.graphicsFilesRead()"))
        self.assertFalse(before.intersection(path for path, _ in held))
        self.assertTrue(any(path.startswith(bundle) and path not in fine and path.endswith(".gltf") for path in before),
                        "the woods drew their own coarse levels")
        released = True
        paths = [path for path, _ in held]
        for _, route in held:
            route.continue_()
        page.wait_for_function("paths => window.__valeDebug.graphicsFilesRead().some(path => paths.includes(path))",
                               arg=paths, timeout=ENTRY_SECONDS * 1000)
        report = self.finish(page, "webgpu-streamed-static")
        self.assertEqual((report["gpu"]["frameErrors"], report["gpu"]["gpuErrors"]), (0, 0))

    def test_auto_falls_back_to_webgl2_without_an_adapter(self):
        page = self.open("auto", webgpu=False)
        self.enter(page)
        self.walk(page)
        report = self.finish(page, "auto-fallback")
        self.assertEqual((report["preference"], report["backend"]), ("auto", "webgl2"))
        self.assertEqual([attempt["backend"] for attempt in report["attempts"]], ["webgpu"])
        self.assertIn("adapter", report["fallbackReason"])
        expect(page.locator(".graphics-notice")).to_be_hidden()
        self.assertGreater(self.webgl_pixels(page), 32, "three.js drew the world on the page canvas")

    def test_forced_webgpu_without_an_adapter_asks_and_plays_with_webgl2(self):
        page = self.open("webgpu", webgpu=False)
        notice = page.locator(".graphics-notice")
        expect(notice).to_contain_text("could not start the game's graphics", timeout=30_000)
        expect(notice).to_contain_text("WebGPU: no WebGPU adapter")
        page.screenshot(path=str(ARTIFACTS / "forced-webgpu-unavailable.png"))
        # Retry asks again while the browser still gives no adapter.
        notice.get_by_role("button", name="Retry").click()
        expect(notice).to_contain_text("could not start the game's graphics", timeout=30_000)
        notice.get_by_role("button", name="Play with WebGL 2").click()
        expect(notice).to_be_hidden()
        self.enter(page)
        report = self.finish(page, "forced-webgpu-declined")
        self.assertEqual((report["preference"], report["backend"]), ("webgpu", "webgl2"))
        self.assertGreater(self.webgl_pixels(page), 32, "three.js drew the world on the page canvas")

    def test_a_lost_webgl_context_is_restored(self):
        page = self.open("webgl2", webgpu=False)
        self.enter(page)
        before = self.webgl_pixels(page)
        self.assertGreater(before, 32)
        page.evaluate("""() => {
          const gl = document.querySelector('#world').getContext('webgl2');
          window.__lose = gl.getExtension('WEBGL_lose_context');
          window.__lose.loseContext();
        }""")
        expect(page.locator(".graphics-notice")).to_contain_text("Restoring", timeout=5_000)
        page.evaluate("window.__lose.restoreContext()")
        expect(page.locator(".graphics-notice")).to_be_hidden(timeout=10_000)
        deadline = time.monotonic() + 30
        while self.webgl_pixels(page) <= 32 and time.monotonic() < deadline:
            self.frames(page, 20)
        report = self.finish(page, "webgl2-context-restored")
        self.assertEqual((report["backend"], report["contextLosses"]), ("webgl2", 1))
        self.assertGreater(self.webgl_pixels(page), 32, "three.js draws the world again on the restored context")


if __name__ == "__main__":
    unittest.main(verbosity=2)
