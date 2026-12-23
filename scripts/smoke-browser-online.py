#!/usr/bin/env python3
"""Real two-page online acceptance: Chromium pages join one real zone host over WebTransport.

Builds and starts `mmorpg-zone-host` with a disposable ECDSA P-256 development
certificate (valid 10 days, as WebTransport certificate hashes require at most
14) on OS-selected ports, serves the production bundle, and opens two pages
with `?server=<admission route>&certHash=<SHA-256>`. One character runs; the
other page must see it move through its own decoded projections. Closing the
running page must remove its unit from the other page's projections once the
host's reconnect grace (one second here) has passed. A second host runs the
combat sandbox, whose fight plays by the fresh rules: two pages fight there and
see each other's figures, shots and the foes (#1945). Nothing is mocked: the
pages use the production bundle, browser WebTransport and the real host.

Prerequisites: those of scripts/smoke-browser.py (a built web/dist, Playwright
Chromium) plus cargo and OpenSSL. Run from the repository root:

    python3 scripts/smoke-browser-online.py

The pages run in a Chromium on the host GPU, so the suite needs one: two Greyhaven pages in
SwiftShader no longer fit (most tests timed out at "Preparing your character…", #1863), and
CI does not run this suite. `MMORPG_SMOKE_RENDERER=webgpu|auto|webgl2` opens the pages with that
`?renderer=` (#1382; `webgl2` by default), checks that the named backend draws and allows the
WebGPU world's longer entry. `MMORPG_SMOKE_RENDERER=swiftshader` opts back into SwiftShader on
WebGL 2 without a preference. The tests that inspect the three.js client's own nodes only apply
to WebGL 2.

Under WSL the default Vulkan backend finds only llvmpipe, a CPU renderer. The GPU is reached by OpenGL over D3D12:

    GALLIUM_DRIVER=d3d12 LD_LIBRARY_PATH=/usr/lib/wsl/lib MMORPG_SMOKE_ANGLE=gl python3 scripts/smoke-browser-online.py

The evidence names the renderer the pages drew with.

Evidence (screenshots, positions, host log) goes to artifacts/browser-online/.
"""
from __future__ import annotations

import base64
import hashlib
import json
import math
import os
from pathlib import Path
import re
import socket
import ssl
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.parse
import urllib.request

from playwright.sync_api import expect, sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from harness import GPU_FLAGS, GREYHAVEN_ZONE, ROOT, SOFTWARE_GL_FLAGS, free_port, host_env, serve_dist
ARTIFACTS = Path(os.environ.get("MMORPG_ONLINE_SMOKE_ARTIFACTS", ROOT / "artifacts" / "browser-online"))
# The renderer preference the pages open with (#1382): WebGL 2 on the host GPU unless set.
RENDERER = os.environ.get("MMORPG_SMOKE_RENDERER", "webgl2")
# SwiftShader, opted into with `swiftshader`: the pages open without a preference on a software WebGL 2.
SOFTWARE = RENDERER == "swiftshader"
# Chromium's WebGL 2 and WebGPU on the host's Vulkan driver, as `scripts/smoke-graphics-backends.py` launches it.
# ANGLE's backend on the GPU: under WSL Mesa has no Vulkan driver for it, only OpenGL over D3D12, which has no WebGPU.
ANGLE = os.environ.get("MMORPG_SMOKE_ANGLE", "vulkan")
GPU_ARGS = GPU_FLAGS(webgpu=ANGLE == "vulkan", angle=ANGLE)
# Entering the world: the WebGPU world first fetches its bundle files, builds its zone and uploads it.
ENTRY_TIMEOUT_MS = 15_000 if SOFTWARE else 90_000
TICK_HZ = 60
# The combat sandbox (`mmorpg_core::sandbox::ZONE_ID`), whose hosted fight plays by the fresh rules (#1945).
SANDBOX_ZONE = 910
GRACE_TICKS = TICK_HZ
READY_TIMEOUT_S = 60
# Units per metre; the run must carry the character well past its neighbours on the spawn grid.
MIN_RUN_UNITS = 300
# The hub to Timber Wolf 108's den along the vale-wolf-hunt scenario's route, which CI keeps walkable: south onto
# the trail, west over the mill bank crossing and the stone apron, up the Wolfrun Climb (#423) and the cutting, and
# along the woods' trunk-grid lines. The old line along z = 2000 ran into the brook's steep west end since Greyhaven
# ground 4 laid the brook along it (#1598, #1863). The climbs have a midpoint each, so no leg outlasts its deadline.
WOLF_ROUTE = [(-1550, 2125), (-3396, 2126), (-3396, 2430), (-4182, 2430), (-4182, 400), (-4182, -1691), (-5378, -1691),
              (-5378, 0), (-5378, 1700), (-8450, 1700), (-8450, 1376)]
# Where the route enters the woods' trunk-grid line z = 1700, out of the den wolf's reach.
WOLF_WOODS = WOLF_ROUTE[:WOLF_ROUTE.index((-5378, 1700)) + 1]


def build_zone_host() -> Path:
    result = subprocess.run(
        ["cargo", "build", "--locked", "-p", "mmorpg-game-server", "--bin", "mmorpg-zone-host", "--message-format=json-render-diagnostics"],
        cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True, timeout=1800,
    )
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message.get("target", {}).get("name") == "mmorpg-zone-host" and message.get("executable"):
            return Path(message["executable"])
    raise RuntimeError("cargo did not report the mmorpg-zone-host executable")


def development_certificate(directory: Path) -> tuple[Path, Path, str]:
    certificate, key = directory / "cert.pem", directory / "key.pem"
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
         "-keyout", str(key), "-out", str(certificate), "-sha256", "-days", "10", "-nodes",
         "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
        check=True, capture_output=True, timeout=60,
    )
    der = ssl.PEM_cert_to_DER_cert(certificate.read_text())
    return certificate, key, base64.b64encode(hashlib.sha256(der).digest()).decode()


class OnlinePages(unittest.TestCase):
    """One real zone host running `ZONE` and the pages that join it; its subclasses hold the tests."""
    ZONE = GREYHAVEN_ZONE

    @classmethod
    def setUpClass(cls):
        dist = ROOT / "web" / "dist"
        if not (dist / "index.html").is_file():
            raise RuntimeError("Build the production web bundle (cd web && bun run build) before online acceptance.")
        ARTIFACTS.mkdir(parents=True, exist_ok=True)
        cls.cleanups = []
        try:
            cls.start(dist)
        except BaseException:
            cls.tearDownClass()
            raise

    @classmethod
    def host_environment(cls):
        return {}

    @classmethod
    def start(cls, dist: Path):
        executable = build_zone_host()
        temporary = tempfile.TemporaryDirectory(prefix="mmorpg-online-smoke-")
        cls.cleanups.append(temporary.cleanup)
        certificate, key, cls.certificate_hash = development_certificate(Path(temporary.name))
        transport_port, status_port = free_port(socket.SOCK_DGRAM), free_port(socket.SOCK_STREAM)
        cls.route = f"https://127.0.0.1:{transport_port}/game/matches/zone-{cls.ZONE}"
        environment = {key_: value for key_, value in os.environ.items() if key_ not in {"MMORPG_RECOVERY_DIR", "MMORPG_CHARACTER_DIR", "MMORPG_PERSISTENCE_MODE", "MMORPG_BIND_IP"}}
        environment.update({
            **host_env(cert=certificate, key=key, zones=cls.ZONE, port=transport_port, status_port=status_port, drain_grace_ms=200,
                       MMORPG_ROUTE_PREFIX="/game", MMORPG_RECONNECT_GRACE_TICKS=GRACE_TICKS),
            **cls.host_environment(),
        })
        cls.host_log = ARTIFACTS / "zone-host.log"
        log = cls.host_log.open("w")
        cls.cleanups.append(log.close)
        cls.host = subprocess.Popen([str(executable)], cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT)
        cls.cleanups.append(cls.stop_host)
        deadline = time.monotonic() + READY_TIMEOUT_S
        while True:
            if cls.host.poll() is not None:
                raise RuntimeError(f"The zone host exited with {cls.host.returncode}:\n{cls.host_log.read_text()}")
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{status_port}/readyz", timeout=1):
                    break
            except (urllib.error.URLError, OSError):
                if time.monotonic() > deadline:
                    raise RuntimeError("The zone host did not become ready.") from None
                time.sleep(0.1)

        cls.server = serve_dist(dist)
        cls.cleanups.append(lambda: (cls.server.shutdown(), cls.server.server_close(), cls.server.thread.join()))
        cls.url = cls.server.url + "?" + urllib.parse.urlencode(
            {"debug": "", "server": cls.route, "certHash": cls.certificate_hash, **({} if SOFTWARE else {"renderer": RENDERER})})

        cls.playwright = sync_playwright().start()
        cls.cleanups.append(cls.playwright.stop)
        cls.browser = cls.playwright.chromium.launch(args=SOFTWARE_GL_FLAGS if SOFTWARE else GPU_ARGS)
        cls.cleanups.append(cls.browser.close)
        probe = cls.browser.new_page()
        cls.renderer = probe.evaluate("""() => {
          const gl = document.createElement('canvas').getContext('webgl2');
          const info = gl?.getExtension('WEBGL_debug_renderer_info');
          return gl ? gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER) : null;
        }""")
        probe.close()
        print(f"The pages draw with {cls.renderer}", file=sys.stderr)

    @classmethod
    def stop_host(cls):
        if cls.host.poll() is None:
            cls.host.terminate()
            try:
                cls.host.wait(timeout=10)
            except subprocess.TimeoutExpired:
                cls.host.kill()
                cls.host.wait()

    @classmethod
    def tearDownClass(cls):
        for cleanup in reversed(cls.cleanups):
            try:
                cleanup()
            except Exception as error:  # Keep cleaning up; the first failure is already reported.
                print(f"cleanup failed: {error}")

    def player_context(self, animated):
        return self.browser.new_context(viewport={"width": 1280, "height": 800}, reduced_motion="no-preference" if animated else "reduce")

    def open_player(self, name: str, *, animated=False, class_label=None):
        context = self.player_context(animated)
        context.add_init_script("""(() => {
          const Original = window.WebTransport;
          // An imported figure plays its clips in its skinned pose, not in its nodes: both count, as in
          // scripts/smoke-browser.py (#1863).
          window.__acceptanceNodes = identity => {
            const nodes = window.__valeDebug.unitNodes(identity).map(({id,transform,modelMatrix}) => ({id,transform,modelMatrix}));
            const model = window.__valeDebug.unitModelPose(identity);
            return model ? [...nodes, {id: `${identity}-model`, model}] : nodes;
          };
          window.__actualTransports = [];
          window.__transportKinds = [];
          window.WebTransport = new Proxy(Original, {construct(Target, args) {
            const transport = Reflect.construct(Target, args, Target);
            window.__actualTransports.push(transport);
            window.__transportKinds.push(new URL(args[0]).pathname.includes('/reconnect/'));
            return transport;
          }});
          // Optional extra uplink delay (#415): `window.__uplinkDelayMs` holds each outgoing write
          // back, in order, on the page's real streams and datagrams.
          const write = WritableStreamDefaultWriter.prototype.write;
          WritableStreamDefaultWriter.prototype.write = function (chunk) {
            const delay = window.__uplinkDelayMs ?? 0;
            if (!delay) return write.call(this, chunk);
            return new Promise((resolve, reject) => setTimeout(() => write.call(this, chunk).then(resolve, reject), delay));
          };
        })();""")
        page = context.new_page()
        errors: list[str] = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        console: list[str] = []
        page.on("console", lambda message: console.append(message.text) if message.type == "error" else None)
        page.goto(self.url)
        enter = page.get_by_role("button", name=re.compile("^Enter World"))
        expect(enter).to_be_enabled(timeout=max(30_000, ENTRY_TIMEOUT_MS))
        expect(page.get_by_role("checkbox", name=re.compile("Play online"))).to_be_checked()
        expect(page.locator("#enter-world-note")).to_contain_text("Join 127.0.0.1:")
        page.screenshot(path=str(ARTIFACTS / f"{name}-selection.png"))
        if class_label:
            page.get_by_role("button", name="Create character", exact=True).click()
            page.get_by_role("radio", name=re.compile(f"^{class_label}")).check()
            page.get_by_role("button", name="Continue", exact=True).click()
            page.get_by_role("button", name="Skip to name", exact=True).click()
            page.get_by_label("Name").fill(name)
            page.get_by_role("button", name="Create character", exact=True).filter(visible=True).click()
        enter.click()
        expect(page.locator("#character-select")).to_be_hidden(timeout=ENTRY_TIMEOUT_MS)
        expect(page.locator("#world-mode")).to_contain_text("online")
        page.locator("#world").focus()
        self.wait_for(page, "window.__valeDebug.projection() !== null")
        if RENDERER in ("webgpu", "auto"):
            # The hosted zone's projections are drawn by the WebGPU world, not by three.js on WebGL 2.
            deadline = time.monotonic() + ENTRY_TIMEOUT_MS / 1000
            while page.evaluate("window.__valeDebug.graphics().worldState") != "drawing":
                self.assertLess(time.monotonic(), deadline, f"The WebGPU world draws the hosted zone: {page.evaluate('window.__valeDebug.graphics()')}; console errors: {console[-5:]}")
                self.frames(page, 30)
            self.assertEqual(page.evaluate("window.__valeDebug.graphics().backend"), "webgpu")
        self.players.append({"name": name, "context": context, "page": page, "errors": errors})
        return page

    def frames(self, page, count=3):
        page.evaluate("""count => new Promise(resolve => {
          function next() { if (--count <= 0) resolve(); else requestAnimationFrame(next); }
          requestAnimationFrame(next);
        })""", count)

    def wait_for(self, page, expression: str, argument=None, timeout_ms=15_000):
        page.wait_for_function(expression, arg=argument, timeout=timeout_ms)

    @staticmethod
    def projection(page):
        return page.evaluate("window.__valeDebug.projection()")

    # Projections also carry creatures and NPCs, whose IDs overlap player IDs: match players by kind too.

    def seen(self, page, player_id: int):
        entities = self.projection(page)["entities"]
        return next((entity for entity in entities if entity["kind"] == "player" and entity["id"] == player_id), None)

    def setUp(self):
        self.players = []
        self.evidence = {}

    def tearDown(self):
        evidence = []
        for player in self.players:
            if not player["page"].is_closed():
                player["page"].screenshot(path=str(ARTIFACTS / f"{player['name']}.png"))
            evidence.append({"page": player["name"], "pageErrors": player["errors"], "projection":self.projection(player["page"]) if not player["page"].is_closed() else None, "actionSamples":player["page"].evaluate("window.__actionSamples ?? []") if not player["page"].is_closed() else []})
            player["context"].close()
        self.evidence["pages"] = evidence
        self.evidence["route"] = self.route
        self.evidence["renderer"] = self.renderer
        (ARTIFACTS / "online-evidence.json").write_text(json.dumps(self.evidence, indent=2))
        for player in self.players:
            self.assertEqual(player["errors"], [], f"{player['name']} raised an uncaught error")

    def ready_for_wolf(self, page, beside_degrees=0):
        """Draws the weapon and turns the camera to Timber Wolf 108, or `beside_degrees` beside it. The action bar acts
        only with the weapon drawn (#802), and with no camera lock on a target (#1320) a shot or bolt leaves along the
        camera's heading."""
        page.locator("#world").focus()
        page.keyboard.press("h")
        self.wait_for(page, "() => window.__valeDebug.worldSource().latestProjection().viewer.weaponDrawn")
        self.face_wolf(page, beside_degrees)

    def face_wolf(self, page, beside_degrees=0):
        """Turns the camera to where Timber Wolf 108 stands now, or `beside_degrees` beside it."""
        entities = self.projection(page)["entities"]
        own = entities[0]["position"]
        wolf = next(entity for entity in entities if entity["kind"] == "creature" and entity["id"] == 108)["position"]
        turn = math.radians(beside_degrees)
        dx, dz = wolf[0] - own[0], wolf[2] - own[2]
        self.face_online_waypoint(page, own[0] + dx * math.cos(turn) + dz * math.sin(turn),
                                  own[2] - dx * math.sin(turn) + dz * math.cos(turn))
        page.locator("#world").focus()

    def face_online_waypoint(self, page, x, z):
        """Right-drag turns the real controller; held input remains owned by production."""
        box = page.locator("#world").bounding_box()
        cx, cy = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        # Align once: subsequent gestures track the camera yaw changed by our pointer.
        if not hasattr(self, "route_camera_yaw"):
            self.route_camera_yaw = {}
        if page not in self.route_camera_yaw:
            tick = self.projection(page)["tick"]
            page.keyboard.down("KeyW")
            self.wait_for(page, "tick => window.__valeDebug.projection().tick >= tick", tick + 3)
            page.keyboard.up("KeyW")
            page.mouse.move(cx, cy)
            page.mouse.down(button="right")
            page.mouse.move(cx, cy + 8)
            tick = self.projection(page)["tick"]
            self.wait_for(page, "tick => window.__valeDebug.projection().tick >= tick", tick + 12)
            self.route_camera_yaw[page] = self.projection(page)["entities"][0]["facing"]
            page.mouse.up(button="right")
        unit = self.projection(page)["entities"][0]
        page.mouse.move(cx, cy)
        page.mouse.down(button="right")
        page.mouse.move(cx, cy + 8)
        import math
        desired = round(math.atan2(x-unit["position"][0], z-unit["position"][2])*65536/(2*math.pi)) % 65536
        delta = (desired-self.route_camera_yaw[page]+32768) % 65536-32768
        page.mouse.move(cx-delta*(2*math.pi/65536)/0.006, cy+8, steps=4)
        self.route_camera_yaw[page] = desired
        self.frames(page, 2)
        page.mouse.up(button="right")

    def nearby(self, pages):
        """Each page's units within 2.5 m of its own, for a stalled route's report."""
        return [[(entity["kind"], entity["id"], entity["position"]) for entity in projection["entities"][1:]
                 if math.dist(entity["position"][::2], projection["entities"][0]["position"][::2]) < 250]
                for projection in map(self.projection, pages)]

    def walk_online_waypoints(self, pages, points):
        route = []
        self.evidence["routeDiagnostics"] = diagnostics = []
        for x, z in points:
            pending = list(pages)
            deadline = time.monotonic() + 25
            try:
                while pending:
                    legs = []
                    for page in list(pending):
                        projection = self.projection(page)
                        unit = projection["entities"][0]
                        at = unit["position"]
                        distance = ((at[0]-x)**2 + (at[2]-z)**2)**0.5
                        diagnostics.append({"goal":[x,z], "player":projection["viewerId"],
                                            "tick":projection["tick"], "at":at,
                                            "facing":unit["facing"], "distance":distance})
                        if distance < 100:
                            pending.remove(page)
                            route.append({"goal":[x,z],"player":projection["viewerId"],"at":at})
                            continue
                        self.face_online_waypoint(page, x, z)
                        # Stop short, then re-aim from the actual authoritative position.
                        ticks = max(1, min(60, int((distance-70)/21)))
                        legs.append((page, ticks))
                    moving = []
                    starts = {}
                    for page, ticks in legs:
                        start = self.projection(page)
                        starts[page] = start
                        page.keyboard.down("KeyW")
                        moving.append((page, start["tick"] + ticks))
                    while moving:
                        for page, until in list(moving):
                            projection = self.projection(page)
                            at = projection["entities"][0]["position"]
                            if projection["tick"] >= until or (at[0]-x)**2+(at[2]-z)**2 < 100**2:
                                page.keyboard.up("KeyW")
                                start = starts[page]
                                diagnostics.append({"goal":[x,z], "player":projection["viewerId"],
                                                    "startTick":start["tick"], "endTick":projection["tick"],
                                                    "startAt":start["entities"][0]["position"], "endAt":at,
                                                    "facing":projection["entities"][0]["facing"],
                                                    "requestedTicks":until-start["tick"]})
                                moving.remove((page, until))
                        if time.monotonic() > deadline:
                            self.fail(f"Held-input route did not reach {(x,z)}: {diagnostics[-4:]}; near: {self.nearby(pending)}")
                        time.sleep(0.02)
                    if time.monotonic() > deadline:
                        self.fail(f"Held-input route did not reach {(x,z)}: {diagnostics[-4:]}; near: {self.nearby(pending)}")
            finally:
                for page in pages:
                    page.keyboard.up("KeyW")
        return route

class OnlineAcceptance(OnlinePages):
    def test_outpost_practice_keeps_the_hud_and_combat_private(self):
        def transport_commands(page):
            # The WebTransport command frame has an eight-byte header. The zone's
            # acknowledgement envelope adds a revision for each set bit of its held mask.
            frames = page.evaluate("window.__practiceWire")
            commands = []
            for frame in frames:
                if frame[1] != 1:
                    continue
                tag = 9
                if frame[tag] == 31:
                    held = (frame[10] << 8) | frame[11]
                    tag = 12 + held.bit_count() * 4
                if frame[tag] == 27:
                    tag += 9  # observed tick followed by the command's own tag
                commands.append(frame[tag])
            return commands

        actor = self.open_player("Outpost trainee", class_label="Arcanist")
        witness = self.open_player("Outpost witness", class_label="Arcanist")
        for page in [actor, witness]:
            page.evaluate("""() => {
                const write = WritableStreamDefaultWriter.prototype.write;
                window.__practiceWire = [];
                WritableStreamDefaultWriter.prototype.write = function(chunk) {
                    if (chunk instanceof Uint8Array) window.__practiceWire.push(Array.from(chunk));
                    return write.call(this, chunk);
                };
                window.__practiceCommand = (command) => window.__valeDebug.worldSource().sendCommand(command);
                window.__practiceView = () => {
                    const debug = window.__valeDebug;
                    const view = debug.complete(debug.worldSource().latestProjection());
                    return {...view, tick:Number(view.tick)};
                };
            }""")
        hud = actor.get_by_role("complementary", name="Training")
        expect(hud).to_be_hidden()
        # Walk with the page's own held input, as the other routes do: injected moves lost to the outbox's
        # resend of the idle keyboard every 50 ms, and since the movement feel's start and stop ramps (#1774) that
        # tug of war crawls (#1863).
        routes = [
            (witness, [(-420, 1250), (-420, 540), (-310, 540)]),
            (actor, [(-460, 1250), (-460, 330), (-365, 245)]),
        ]
        for page, points in routes:
            self.walk_online_waypoints([page], points)
        expect(hud).to_be_visible(timeout=ENTRY_TIMEOUT_MS)
        expect(witness.get_by_role("complementary", name="Training")).to_be_visible()
        before = actor.evaluate("window.__practiceView()")
        actor.evaluate("window.__practiceWire.length = 0")
        found = actor.evaluate("""() => [
            window.__practiceCommand({kind:'select-target',target:{kind:'creature',id:905}}),
            window.__practiceCommand({kind:'swing',facing:16384,aim:0}),
        ]""")
        self.assertEqual(found, [None, None])
        expect(hud.locator(".training-log")).to_contain_text("Miss")
        for index, target in enumerate([905, 906, 907]):
            local = actor.evaluate("""id => {
                const view = window.__practiceView();
                const target = {kind:'creature',id};
                const [x,,z] = view.entities[0].position;
                const [tx,,tz] = view.entities.find(e => e.entityId === id && e.kind === 'creature').position;
                const facing = Math.round(Math.atan2(tx-x,tz-z) * 65536/(2*Math.PI)) & 65535;
                return [
                    window.__practiceCommand({kind:'training',control:'reset-cooldowns'}),
                    window.__practiceCommand({kind:'training',control:'refill-resource'}),
                    window.__practiceCommand({kind:'select-target',target}),
                    window.__practiceCommand({kind:'use-ability',ability:9,target,facing}),
                ];
            }""", target)
            self.assertEqual(local, [None] * 4)
            try:
                self.wait_for(actor, "index => window.__practiceView().viewer.training.log.some(hit => hit.dummy === index && hit.damage > 0)", index)
            except Exception:
                self.evidence["lastTrainingReport"] = actor.evaluate("window.__practiceView().viewer.training")
                raise
        after = actor.evaluate("window.__practiceView()")
        report = after["viewer"]["training"]
        self.assertEqual(report["hits"], 3)
        self.assertEqual(report["total"], sum(hit["damage"] for hit in report["log"]))
        traffic = transport_commands(actor)
        self.assertTrue(traffic, "The transport tap captured normal movement heartbeats")
        self.assertEqual(set(traffic), {1}, "Only movement commands reached transport during practice")
        self.assertEqual(witness.evaluate("window.__practiceView()")["viewer"]["training"]["total"], 0)
        expect(witness.get_by_role("complementary", name="Training").locator(".training-log")).to_be_empty()
        self.assertIsNone(witness.evaluate("""() => {
            const view = window.__practiceView();
            const [x,,z] = view.entities[0].position;
            const [tx,,tz] = view.entities.find(e => e.entityId === 905 && e.kind === 'creature').position;
            const facing = Math.round(Math.atan2(tx-x,tz-z) * 65536/(2*Math.PI)) & 65535;
            return window.__practiceCommand({kind:'use-ability',ability:9,target:{kind:'creature',id:905},facing});
        }"""))
        self.wait_for(witness, "() => window.__practiceView().viewer.training.hits === 1")
        self.assertEqual(actor.evaluate("window.__practiceView().viewer.training.total"), report["total"])
        hud.get_by_text("Show hitboxes and hurtboxes").click()
        self.wait_for(actor, "() => window.__valeDebug.trainingGeometryDrawn()")
        actor.screenshot(path=str(ARTIFACTS / f"outpost-training-{'swiftshader' if SOFTWARE else RENDERER}-hud.png"))
        hud.get_by_role("button", name=re.compile("^Training")).click()
        expect(hud.get_by_role("button", name=re.compile("^Training.*DPS"))).to_have_attribute("aria-expanded", "false")
        hud.get_by_role("button", name=re.compile("^Training")).click()
        hud.get_by_role("button", name="Reset cooldowns").click()
        hud.get_by_role("button", name="Refill Mana").click()
        self.wait_for(actor, """() => {
            const v = window.__practiceView().viewer;
            return v.globalCooldown === 0 && v.resource.value === v.resource.max;
        }""")
        hud.get_by_role("button", name="Clear statistics").click()
        expect(hud.locator(".training-log")).to_be_empty()
        traffic = transport_commands(actor)
        self.assertEqual(set(traffic), {1}, "Reset actions stayed out of transport")
        cleared_at = actor.evaluate("Number(window.__practiceView().viewer.training.started)")
        self.evidence.update({"training": report, "hostSequenceBefore": before["acknowledgedSequence"],
                              "hostSequenceAfterPractice": after["acknowledgedSequence"],
                              "transportCommandTags": sorted(set(traffic)), "movementWrites": len(traffic),
                              "privateTransportWrites": 0})
        self.walk_online_waypoints([actor], [(0, 330)])
        expect(hud).to_be_hidden()
        ordinary = actor.evaluate("window.__practiceView()")
        for key in ["health", "experience", "copper", "swordMastery", "swordPractice", "spearMastery", "spearPractice", "resource", "globalCooldown"]:
            self.assertEqual(ordinary["viewer"][key], before["viewer"][key], key)
        self.assertEqual(ordinary["cooldowns"], before["cooldowns"])
        self.walk_online_waypoints([actor], [(-365, 245)])
        expect(hud).to_be_visible()
        expect(hud.locator(".training-log")).to_be_empty()
        self.assertGreater(actor.evaluate("Number(window.__practiceView().viewer.training.started)"), cleared_at)
        self.evidence["ordinaryStateUnchanged"] = True

    def test_settings_blocks_local_input_while_the_online_zone_keeps_advancing(self):
        actor = self.open_player("settings-actor")
        watcher = self.open_player("settings-watcher")
        actor_id = self.projection(actor)["viewerId"]
        self.wait_for(watcher, "id => window.__valeDebug.projection().entities.some(entity => entity.kind === 'player' && entity.id === id)", actor_id)
        actor.keyboard.down("KeyW")
        self.frames(actor, 6)
        actor.locator("#world-settings").click()
        expect(actor.locator("#settings-dialog")).to_be_visible()
        opened = self.projection(actor)["tick"]
        self.wait_for(actor, "tick => window.__valeDebug.projection().tick >= tick", opened + 8)
        self.wait_for(watcher, "tick => window.__valeDebug.projection().tick >= tick", opened + 8)
        stopped = self.seen(watcher, actor_id)["position"]
        self.wait_for(watcher, "tick => window.__valeDebug.projection().tick >= tick", opened + 20)
        still = self.seen(watcher, actor_id)["position"]
        self.assertEqual([stopped[0], stopped[2]], [still[0], still[2]], "The other client sees the Settings player's movement stop")
        actor.screenshot(path=str(ARTIFACTS / "settings-online.png"))
        actor.locator("#settings-close").click()
        closed = self.projection(actor)["tick"]
        self.wait_for(watcher, "tick => window.__valeDebug.projection().tick >= tick", closed + 12)
        resumed = self.seen(watcher, actor_id)["position"]
        self.assertEqual([still[0], still[2]], [resumed[0], resumed[2]], "Closing Settings cannot resurrect the old held input")
        actor.keyboard.up("KeyW")
        self.evidence["settings"] = {"openedTick": opened, "closedTick": closed, "observerTick": self.projection(watcher)["tick"], "stopped": stopped, "afterClose": resumed}

    def test_remote_procedural_attack_cast_impact_and_departure(self):
        """Two real sessions observe ordinary attacks, accepted casts and confirmed impacts.

        Both travel the existing Greyhaven route via ordinary movement commands.
        The watcher never attacks: no fake projection, teleport or client resolver.
        """
        actor = self.open_player("ActorMage", animated=True, class_label="Arcanist")
        watcher = self.open_player("Observer", animated=True)
        actor_id = self.projection(actor)["viewerId"]
        for page in (actor, watcher):
            page.evaluate("""() => {
              window.__actionSamples = [];
              const source = window.__valeDebug.worldSource();
              const advance = source.advance.bind(source);
              const observed = [];
              source.advance = (...args) => {
                const projections = advance(...args);
                observed.push(...projections);
                return projections;
              };
              const record = () => {
                const d = window.__valeDebug, p = d.complete(d.worldSource().latestProjection());
                if (p) window.__actionSamples.push({
                  tick: Number(p.tick), viewerId: p.viewerId, health: p.viewer.health,
                  inCombat: p.viewer.inCombat, events: observed.splice(0).flatMap(snapshot => window.__valeDebug.complete(snapshot).events.map(e => ({...e}))),
                  nodes: window.__acceptanceNodes(`unit-player-${window.__observedActor ?? p.viewerId}`),
                  effects: d.presentationFrame().effectNodes,
                  // Since #894 the effects kit draws impacts and spell visuals as instances, not nodes.
                  kitEffects: d.kitEffects().shown,
                  combatText: [...document.querySelectorAll('.combat-text-entry')].map(e => e.textContent),
                });
                if (window.__actionSamples.length > 256) window.__actionSamples.shift();
                requestAnimationFrame(record);
              };
              requestAnimationFrame(record);
            }""")
        watcher.evaluate("id => window.__observedActor = id", actor_id)
        # One at a time: on the mill bank's narrow way and the woods' trunk-grid line the first body blocks the other.
        # The watcher waits out of the den wolf's reach while the actor walks to the den, then closes to 15 m: near
        # enough to draw the actor's model in full, far enough that the wolf does not run for it (#1863).
        self.evidence["normalInputRoute"] = (self.walk_online_waypoints([watcher], WOLF_WOODS + [(-5950, 1700)])
                                             + self.walk_online_waypoints([actor], WOLF_ROUTE)
                                             + self.walk_online_waypoints([watcher], [(-6950, 1700)]))
        for page in (actor, watcher):
            self.wait_for(page, "window.__valeDebug.projectedUnits().some(e => e.kind === 'creature' && e.id === 108)")
        self.ready_for_wolf(actor)
        actor.evaluate("window.__valeDebug.worldSource().sendCommand({kind:'select-target',target:{kind:'creature',id:108}})")
        # Digit1 is the ordinary production ability binding; the host resolves it. A bolt flies where the camera faced
        # when the cast began (#1320), and a wandering wolf can leave that line within the cast: aim again and recast.
        observed = """id => window.__actionSamples.some(s => s.events.some(e => e.kind === 'damage-observed' && e.source.kind === 'player' && e.source.id === id && e.amount > 0))"""
        for attempt in range(3):
            if attempt:
                self.face_wolf(actor)
            actor.keyboard.press("Digit1")
            self.wait_for(watcher, """id => window.__actionSamples.some(s => s.events.some(e => e.kind === 'cast-started' && e.source.kind === 'player' && e.source.id === id))""", actor_id)
            try:
                self.wait_for(watcher, observed, actor_id, timeout_ms=6_000)
                break
            except Exception:
                if attempt == 2:
                    raise
        # A swing (#517); even a whiff is an observed attempt.
        actor.evaluate("window.__valeDebug.worldSource().sendCommand({kind:'swing', facing: 0})")
        self.wait_for(watcher, """id => window.__actionSamples.some(s => s.events.some(e => e.kind === 'attack-performed' && e.source.kind === 'player' && e.source.id === id))""", actor_id, timeout_ms=20_000)
        samples = watcher.evaluate("window.__actionSamples")
        relevant = [sample for sample in samples if any(event.get("source") == {"kind": "player", "id": actor_id} for event in sample["events"])]
        self.assertTrue(relevant)
        self.assertTrue(any(sample["effects"] or sample["kitEffects"] for sample in relevant), "Real observer frames draw confirmed effects")
        self.assertGreater(len({json.dumps(sample["nodes"], sort_keys=True) for sample in relevant}), 1, "Remote model actually plays through changing nodes")
        for sample in relevant:
            self.assertFalse(any(event["kind"] == "damage-dealt" and event.get("source", {}).get("id") == actor_id for event in sample["events"]), "Watcher is not credited with another actor's damage")
        watcher.screenshot(path=str(ARTIFACTS / "remote-procedural-action.png"))
        before_resume = self.projection(watcher)
        watcher_id = before_resume["viewerId"]
        # A normal accepted Firebolt supplies a live effect immediately before interruption.
        actor.keyboard.press("Digit1")
        self.wait_for(watcher, """() => {
          const d = window.__valeDebug, effects = d.presentationFrame().effectNodes;
          if (!effects.length) return false;
          window.__resumeBefore = effects.map(e => e.id);
          window.__resumeDuring = [];
          const observe = () => {
            if (d.worldSource().linkState() === 'reconnecting') {
              window.__resumeDuring.push(d.presentationFrame().effectNodes.map(e => e.id));
            }
            if (window.__actualTransports.length < 2 || d.worldSource().linkState() !== 'connected') requestAnimationFrame(observe);
          };
          requestAnimationFrame(observe);
          window.__actualTransports.at(-1).close({closeCode:0,reason:'acceptance path interruption'});
          return true;
        }""", timeout_ms=10_000)
        self.wait_for(watcher, "window.__actualTransports.length === 2 && window.__valeDebug.worldSource().linkState() === 'connected'", timeout_ms=15_000)
        self.wait_for(watcher, "tick => window.__valeDebug.projection().tick > tick", before_resume["tick"])
        self.assertEqual(self.projection(watcher)["viewerId"], watcher_id, "Real resume retains the same player")
        self.assertEqual(watcher.evaluate("window.__transportKinds"), [False, True], "Second connection uses the real reconnect route")
        cleanup = watcher.evaluate("""() => ({before:window.__resumeBefore, during:window.__resumeDuring,
          after:window.__valeDebug.presentationFrame().effectNodes.map(e => e.id)})""")
        self.assertTrue(cleanup["before"], "Actual transient geometry was active at interruption")
        self.assertTrue(cleanup["during"], "Observed a real reconnecting frame")
        self.assertTrue(all(not set(ids).intersection(cleanup["before"]) for ids in cleanup["during"]), "Reconnecting frames clear prior effect identities")
        self.assertFalse(set(cleanup["after"]).intersection(cleanup["before"]), "Resume does not replay prior effects; new authoritative effects are allowed")
        resume = {"beforeTick":before_resume["tick"], "after":self.projection(watcher), "transportKinds":watcher.evaluate("window.__transportKinds"), "cleanup":cleanup}
        self.evidence["realReconnect"] = resume
        watcher.screenshot(path=str(ARTIFACTS / "remote-procedural-resumed.png"))
        actor.close()
        self.wait_for(watcher, "id => !window.__valeDebug.projection().entities.some(e => e.kind === 'player' && e.id === id)", actor_id)
        self.wait_for(watcher, "id => window.__valeDebug.unitNodes(`unit-player-${id}`).length === 0", actor_id)
        self.evidence.update({"actorId": actor_id, "remoteActionSamples": relevant, "departedActorNodes": watcher.evaluate("id => window.__valeDebug.unitNodes(`unit-player-${id}`)", actor_id)})

    def wind_up_cycle(self, page, viewer_id):
        """Presses Digit1 and returns the frames from the press until the zone's answer has played out."""
        page.evaluate("() => { window.__windup.length = 0; window.__pressedAt = performance.now(); }")
        page.keyboard.press("Digit1")
        self.wait_for(page, """id => window.__windup.some(s => s.events.some(e => e.kind === 'error'
          || (e.kind === 'ability-used' && e.source.kind === 'player' && e.source.id === id)))""", viewer_id, timeout_ms=10_000)
        # The imported bow figure's release clip starts at the zone's answer and passes the wind-up's 0.31 s about 20
        # frames later: sample 40, so the accepted shot's check is not a race (#1863). A refusal plays no release.
        self.frames(page, 40)
        return page.evaluate("() => ({pressedAt: window.__pressedAt, samples: window.__windup.slice()})")

    @staticmethod
    def wind_up_phases(cycle, viewer_id):
        """Splits a cycle at the zone's answer: the wound-up clips up to it, the frames from it, the answer and its delay."""
        samples = cycle["samples"]
        answer = next(index for index, sample in enumerate(samples) if any(
            event["kind"] == "error" or (event["kind"] == "ability-used" and event["source"] == {"kind": "player", "id": viewer_id})
            for event in sample["events"]))
        # The arms' own clips: the upper body's target (its crossfade may still be at zero weight
        # on a slow headless frame) and upper-body layers other than the clip shared with the legs.
        def upper(sample):
            animation = sample["animation"] or {"layers": [], "lower": [None, 0], "upper": [None, 0]}
            clips = {layer["clip"] for layer in animation["layers"] if layer["mask"] == "upper" and layer["weight"] > 0}
            clips.add(animation["upper"][0])
            return clips - {animation["lower"][0], None}
        # A sample records the frame drawn before its events were applied, so the answer's own
        # sample still shows the frame before the answer.
        wound = set().union(*(upper(sample) for sample in samples[:answer + 1]))
        events = [event["kind"] for event in samples[answer]["events"]]
        return wound, samples[answer:], events, round(samples[answer]["at"] - cycle["pressedAt"])

    def test_local_wind_up_waits_for_the_hosted_zone_with_and_without_delay(self):
        """Atlas 6.6.10 (#415): an attack press winds the character up at once, before the real zone answers.

        The zone's accepted Aimed Shot continues the wind-up into the shot; its refusal (the
        running cooldown) lets the wind-up fade without a shot. Both run without and with 150 ms of
        extra uplink delay on the page's real WebTransport datagrams. Nothing is mocked.
        """
        page = self.open_player("WindupRanger", animated=True, class_label="Ranger")
        viewer_id = self.projection(page)["viewerId"]
        self.wait_for(page, "window.__valeDebug.viewerAnimation() !== null", timeout_ms=30_000)
        page.evaluate("""() => {
          window.__windup = [];
          const source = window.__valeDebug.worldSource();
          const advance = source.advance.bind(source);
          const observed = [];
          source.advance = (...args) => { const projections = advance(...args); observed.push(...projections); return projections; };
          const record = () => {
            window.__windup.push({at: performance.now(), animation: window.__valeDebug.viewerAnimation(),
              events: observed.splice(0).flatMap(snapshot => window.__valeDebug.complete(snapshot).events.filter(e => e.kind === 'error' || e.kind === 'ability-used').map(e => ({...e})))});
            if (window.__windup.length > 4000) window.__windup.shift();
            requestAnimationFrame(record);
          };
          requestAnimationFrame(record);
        }""")
        # 15 m from the den, out of its wolf's reach but within Aimed Shot's 30 m, and the shots aimed beside it: the
        # zone accepts them without the wolf answering, whose blows would cut the wind-up's clips (#1863).
        self.walk_online_waypoints([page], WOLF_WOODS + [(-6950, 1700)])
        self.wait_for(page, "window.__valeDebug.projectedUnits().some(e => e.kind === 'creature' && e.id === 108)")
        # Standing idle again: one whole-body clip, no strike or wind-up layered over it.
        settled = "() => { const layers = window.__valeDebug.viewerAnimation()?.layers ?? []; return layers.length === 1 && layers[0].mask === 'all' && layers[0].clip.startsWith('Idle'); }"
        cooling = "() => window.__valeDebug.worldSource().latestProjection().cooldowns.some(c => c.ability === 5)"
        page.evaluate("window.__valeDebug.worldSource().sendCommand({kind:'select-target',target:{kind:'creature',id:108}})")
        self.ready_for_wolf(page, beside_degrees=30)
        self.wait_for(page, "() => window.__valeDebug.worldSource().latestProjection().viewer.target?.id === 108")
        runs = {}
        for delay in (0, 150):
            page.evaluate("ms => window.__uplinkDelayMs = ms", delay)
            self.wait_for(page, f"() => !({cooling})() && window.__valeDebug.worldSource().latestProjection().viewer.globalCooldown === 0", timeout_ms=20_000)
            self.wait_for(page, settled)
            accepted = self.wind_up_phases(self.wind_up_cycle(page, viewer_id), viewer_id)
            wound, after, events, answered_ms = accepted
            self.assertIn("ability-used", events, f"the zone accepts the shot at {delay} ms: {events}")
            self.assertTrue(wound, f"the press winds up before the zone answers at {delay} ms")
            self.assertTrue(any(layer["clip"] in wound and layer["time"] > 0.31 for sample in after for layer in (sample["animation"] or {}).get("layers", [])),
                            f"the accepted shot continues past the wind-up at {delay} ms: wound {wound}, answered after {answered_ms} ms, then "
                            f"{[[(layer['clip'], round(layer['time'], 2)) for layer in (sample['animation'] or {}).get('layers', []) if layer['mask'] == 'upper'] for sample in after[:12]]}")
            # Aimed Shot's 6 s cooldown is still running: the zone refuses the next one.
            self.wait_for(page, settled, timeout_ms=10_000)
            self.assertTrue(page.evaluate(cooling), f"the cooldown still runs for the refusal at {delay} ms")
            refused = self.wind_up_phases(self.wind_up_cycle(page, viewer_id), viewer_id)
            wound_refused, after_refused, refused_events, refused_ms = refused
            self.assertIn("error", refused_events, f"the zone refuses the shot on cooldown at {delay} ms")
            self.assertTrue(wound_refused, f"the refused press also winds up first at {delay} ms")
            self.assertFalse(any(layer["clip"] in wound_refused and layer["time"] > 0.31 for sample in after_refused for layer in (sample["animation"] or {}).get("layers", [])),
                             f"a refused wind-up never shows the shot at {delay} ms")
            last = after_refused[-1]["animation"]["layers"]
            self.assertFalse(any(layer["clip"] in wound_refused for layer in last), f"the refused wind-up has faded at {delay} ms: {last}")
            runs[delay] = {"windUp": sorted(wound), "acceptedAfterMs": answered_ms, "refusedAfterMs": refused_ms, "refusal": refused_events}
        self.assertGreaterEqual(runs[150]["acceptedAfterMs"], 140, f"the uplink delay reached the zone: {runs}")
        page.evaluate("window.__uplinkDelayMs = 0")
        page.screenshot(path=str(ARTIFACTS / "wind-up-online.png"))
        self.evidence["windUp"] = runs

    def test_two_pages_see_the_same_inn_door(self):
        """The inn door (#158) is zone state: one player opens and closes it, both pages see it."""
        opener = self.open_player("door-opener")
        watcher = self.open_player("door-watcher")
        door = "() => window.__valeDebug.worldSource().latestProjection().doors.find(d => d.door === 1)?.open"
        for page in (opener, watcher):
            self.assertFalse(page.evaluate(door), "The door is closed at zone start")
        spawn = self.projection(opener)["entities"][0]["position"]
        # Short legs: each waypoint has its own deadline.
        legs = [(x, spawn[2]) for x in range(spawn[0] + 1000, 1495, 1000)] + [(1495, spawn[2]), (1495, 560)]
        self.route = self.walk_online_waypoints([opener], legs)
        opener.locator("#world").focus()
        opener.keyboard.press("e")
        for page in (opener, watcher):
            self.wait_for(page, f"{door} === true")
        self.frames(watcher, 20)
        watcher.screenshot(path=str(ARTIFACTS / "door-watcher-open.png"))
        # A leaf stays put for DOOR_COOLDOWN_TICKS (1.5 s) after it moves; a GPU page's 20 frames are far shorter,
        # and the zone refused the close as DoorBusy (#1863). Close once the cooldown has passed.
        opened = self.projection(opener)["tick"]
        self.wait_for(opener, "tick => window.__valeDebug.projection().tick >= tick", opened + 2 * TICK_HZ)
        opener.keyboard.press("e")
        for page in (opener, watcher):
            self.wait_for(page, f"{door} === false")
        self.evidence["doorOpenerAt"] = self.projection(opener)["entities"][0]["position"]

    def test_own_movement_is_predicted_before_the_host_acknowledges(self):
        page = self.open_player("prediction")
        page.evaluate("""() => {
          window.__uplinkDelayMs = 600;
          const source = window.__valeDebug.worldSource();
          const initial = source.latestProjection();
          const self = initial.units.find("player", initial.viewerId);
          const start = [initial.units.x(self), initial.units.z(self)];
          const send = source.sendCommand.bind(source);
          let sequence = null;
          source.sendCommand = command => {
            const sent = send(command);
            if (command.kind === "move" && command.forward !== 0) { sequence ??= sent; }
            return sent;
          };
          function frame() {
            const projection = source.latestProjection();
            const body = source.shown().ownBody;
            const displacement = body ? Math.hypot(body[0] - start[0], body[2] - start[1]) : 0;
            if (sequence !== null && displacement > 1) {
              window.__predictionEvidence = {sequence, acknowledged: projection.acknowledgedSequence, displacement};
              source.sendCommand = send;
            } else {
              requestAnimationFrame(frame);
            }
          }
          requestAnimationFrame(frame);
        }""")
        page.keyboard.down("KeyW")
        try:
            self.wait_for(page, "Boolean(window.__predictionEvidence)", timeout_ms=3000)
        finally:
            page.evaluate("window.__uplinkDelayMs = 0")
            page.keyboard.up("KeyW")
        evidence = page.evaluate("window.__predictionEvidence")
        self.assertLess(evidence["acknowledged"], evidence["sequence"])
        self.wait_for(page, """seq => {
          const source = window.__valeDebug.worldSource();
          const projection = source.latestProjection();
          const body = source.shown().ownBody;
          const self = projection.units.find("player", projection.viewerId);
          return body && projection.acknowledgedSequence > seq &&
            Math.hypot(body[0] - projection.units.x(self), body[2] - projection.units.z(self)) <= 1;
        }""", evidence["sequence"])
        self.evidence["movementBeforeAcknowledgement"] = evidence
        before_resume = self.projection(page)
        page.evaluate("window.__actualTransports.at(-1).close({closeCode:0, reason:'test prediction after resume'})")
        self.wait_for(page, """() => {
          const source = window.__valeDebug.worldSource();
          return window.__transportKinds.length === 2 && source.linkState() === 'connected' &&
            source.shown().ownBody !== null;
        }""")
        resumed = self.projection(page)
        self.assertEqual(page.evaluate("window.__transportKinds"), [False, True])
        self.assertEqual(resumed["viewerId"], before_resume["viewerId"])
        self.assertGreater(resumed["tick"], before_resume["tick"])
        self.evidence["predictionResume"] = {"viewerId": resumed["viewerId"], "tick": resumed["tick"]}

    def test_two_pages_share_one_zone_host(self):
        runner = self.open_player("runner")
        watcher = self.open_player("watcher")
        runner_id = self.projection(runner)["viewerId"]
        watcher_id = self.projection(watcher)["viewerId"]
        self.assertNotEqual(runner_id, watcher_id, "Each page is admitted as its own player")

        # Both players stand on the spawn plaza, inside each other's interest radius.
        self.wait_for(watcher, "id => window.__valeDebug.projection().entities.some(e => e.kind === 'player' && e.id === id)", runner_id)
        self.wait_for(runner, "id => window.__valeDebug.projection().entities.some(e => e.kind === 'player' && e.id === id)", watcher_id)
        start = self.seen(watcher, runner_id)["position"]
        own_start = self.projection(runner)["entities"][0]["position"]
        self.assertEqual(self.projection(runner)["entities"][0]["id"], runner_id)

        # W runs the runner forward; the watcher sees it through its own projections.
        runner.keyboard.down("KeyW")
        self.frames(runner, 30)
        runner.keyboard.up("KeyW")
        self.frames(runner, 4)
        self.wait_for(watcher, """([id, start, distance]) => {
          const unit = window.__valeDebug.projection().entities.find(e => e.kind === 'player' && e.id === id);
          return unit && Math.hypot(unit.position[0] - start[0], unit.position[2] - start[2]) > distance;
        }""", [runner_id, start, MIN_RUN_UNITS])
        moved = self.seen(watcher, runner_id)["position"]
        own_moved = self.projection(runner)["entities"][0]["position"]
        self.assertGreater(abs(own_moved[0] - own_start[0]) + abs(own_moved[2] - own_start[2]), MIN_RUN_UNITS)
        # The watcher did not move: only the runner's intent reached the host.
        self.assertEqual(self.projection(watcher)["entities"][0]["id"], watcher_id)
        expect(watcher.locator("#connection-status")).to_have_text("")
        runner.screenshot(path=str(ARTIFACTS / "runner-moved.png"))
        watcher.screenshot(path=str(ARTIFACTS / "watcher-sees-runner.png"))

        # Closing the runner's page ends its session; the host removes the unit after its grace.
        self.players[0]["page"].close()
        closed_at = time.monotonic()
        self.wait_for(watcher, "id => !window.__valeDebug.projection().entities.some(e => e.kind === 'player' && e.id === id)", runner_id,
                      timeout_ms=15_000)
        gone_after = time.monotonic() - closed_at
        expect(watcher.locator("#character-select")).to_be_hidden()
        self.evidence.update({
            "runnerId": runner_id,
            "watcherId": watcher_id,
            "runnerStartSeenByWatcher": start,
            "runnerMovedSeenByWatcher": moved,
            "runnerOwnStart": own_start,
            "runnerOwnMoved": own_moved,
            "graceSeconds": GRACE_TICKS / TICK_HZ,
            "runnerGoneFromWatcherAfterSeconds": round(gone_after, 2),
            "watcherTick": self.projection(watcher)["tick"],
        })


class FreshFightAcceptance(OnlinePages):
    """Two pages in the combat sandbox a zone host runs, whose fight plays by the fresh rules (#1945): what
    each draws of the other and of the foes is rebuilt from its own projections."""
    ZONE = SANDBOX_ZONE

    def fighters(self, page):
        return page.evaluate("window.__valeDebug.freshFighters()")

    def take_the_mouse(self, page):
        page.locator("#world").click()
        self.wait_for(page, "document.pointerLockElement === document.querySelector('#world')")
        self.wait_for(page, "window.__valeDebug.controls().pointer === 'camera'")

    def look(self, page, x, z, pitch=0):
        """Turns the camera, and with it the fighter's look, toward the point, by locked mouse motion."""
        page.evaluate("""([x, z, pitch]) => {
          const canvas = document.querySelector('#world');
          const [ox,, oz] = window.__valeDebug.projection().entities[0].position;
          const turn = Math.atan2(x - ox, z - oz) - window.__valeDebug.controls().heading;
          const dx = -Math.atan2(Math.sin(turn), Math.cos(turn)) / 0.006;
          for (let i = 0; i < 5; i++) {
            canvas.dispatchEvent(new PointerEvent('pointermove', {bubbles: true, pointerId: 1, pointerType: 'mouse',
              isPrimary: true, movementX: dx / 5, movementY: pitch / 5}));
          }
        }""", [x, z, pitch])
        self.frames(page, 20)
        off = page.evaluate("""([x, z]) => {
          const [ox,, oz] = window.__valeDebug.projection().entities[0].position;
          const turn = Math.atan2(x - ox, z - oz) - window.__valeDebug.controls().heading;
          return Math.abs(Math.atan2(Math.sin(turn), Math.cos(turn)));
        }""", [x, z])
        self.assertLess(off, 0.2, "the locked mouse turned the camera to the point")

    def watch(self, page, player_id):
        """Samples, frame by frame, what `page` draws of the fighter and the foes and the shots it sees."""
        page.evaluate("""id => {
          const seen = window.__seen = {reach: [], shots: 0, feet: [], foes: {}, stop: false};
          const span = (range, value) => [Math.min(range?.[0] ?? value, value), Math.max(range?.[1] ?? value, value)];
          (function next() {
            if (seen.stop) return;
            const drawn = window.__valeDebug.freshFighters();
            const body = drawn.bodies.find(({player}) => player === id);
            if (body) {
              seen.reach.push(Math.hypot(body.hand[0] - body.head[0], body.hand[2] - body.head[2]));
              seen.feet.push([body.head[0], body.head[2]]);
            }
            for (const {foe, capsules} of drawn.foes) {
              // How far its first and last capsules lie apart: the pose's own shape, wherever the body stands.
              const bend = Math.hypot(...[0, 1, 2].map(axis => capsules.at(-1)[axis] - capsules[0][axis]));
              seen.foes[foe] = {bend: span(seen.foes[foe]?.bend, bend), at: capsules[0].slice(0, 3)};
            }
            const view = window.__valeDebug.complete(window.__valeDebug.worldSource().latestProjection());
            seen.shots = Math.max(seen.shots, view.projectiles.length);
            requestAnimationFrame(next);
          })();
        }""", player_id)

    def watched(self, page):
        return page.evaluate("(() => { window.__seen.stop = true; return window.__seen; })()")

    def press(self, page, held=6, button="left"):
        page.mouse.down(button=button)
        self.frames(page, held)
        page.mouse.up(button=button)

    def health(self, page, creature):
        return page.evaluate("""id => window.__valeDebug.complete(window.__valeDebug.worldSource().latestProjection())
          .entities.find(e => e.kind === 'creature' && e.entityId === id)?.healthPercent ?? null""", creature)

    def test_two_pages_fight_in_one_fresh_zone(self):
        archer = self.open_player("fresh-archer", animated=True, class_label="Ranger")
        warden = self.open_player("fresh-warden", animated=True, class_label="Warden")
        pages = {"archer": archer, "warden": warden}
        ids = {name: self.projection(page)["viewerId"] for name, page in pages.items()}
        for page in pages.values():
            self.wait_for(page, "ids => { const {players} = window.__valeDebug.freshFighters(); return ids.every(id => players.includes(id)); }", list(ids.values()))
            foes = {foe["foe"]: foe for foe in self.fighters(page)["foes"]}
            self.assertEqual(set(foes), {"bandit", "brute", "wolf"}, "every foe of the sandbox stands in the page")
            expect(page.locator(".fresh-fight")).to_be_visible()
            self.take_the_mouse(page)
        bandit = foes["bandit"]
        x, z = bandit["capsules"][0][0] * 100, bandit["capsules"][0][2] * 100

        # The archer looses its chain at the bandit; the warden's page sees its body draw and its arrows fly.
        self.look(archer, x, z)
        self.look(warden, x, z)
        self.watch(warden, ids["archer"])
        for _ in range(4):
            self.press(archer, held=40)
            self.frames(archer, 20)
        shot = self.watched(warden)
        self.assertGreater(max(shot["reach"]) - min(shot["reach"]), 0.1, "the archer's figure moves on the other page")
        self.assertGreater(shot["shots"], 0, "the archer's arrows fly on the other page")

        # The warden swings, charges, uses a slot and rolls; the archer's page sees the figure do it.
        def seen_by_archer(act):
            self.watch(archer, ids["warden"])
            act()
            self.frames(warden, 60)
            return self.watched(archer)

        def slot():
            warden.keyboard.press("KeyR")

        def roll():
            warden.keyboard.press("ShiftLeft")

        seen = {"swing": seen_by_archer(lambda: self.press(warden, held=30)),
                "charge": seen_by_archer(lambda: self.press(warden, held=60, button="right")),
                "slot": seen_by_archer(slot), "roll": seen_by_archer(roll)}
        moved = {name: max(run["reach"]) - min(run["reach"]) for name, run in seen.items()}
        self.evidence["wardenSeenByArcher"] = moved
        self.assertGreater(moved["swing"], 0.2, "the warden's cut shows on the other page")
        self.assertGreater(moved["charge"], 0.2, "the warden's charged blow shows on the other page")
        feet = seen["roll"]["feet"]
        self.assertGreater(math.dist(feet[0], feet[-1]), 1.0, "the roll carries the warden on the other page")

        # Struck from afar, the bandit comes and swings: its own pose changes on both pages.
        self.watch(warden, ids["archer"])
        deadline = time.monotonic() + 40
        while self.health(archer, bandit["creature"]) == 100:
            self.assertLess(time.monotonic(), deadline, "no arrow struck the bandit")
            at = next(foe for foe in self.fighters(archer)["foes"] if foe["foe"] == "bandit")["capsules"][1]
            self.look(archer, at[0] * 100, at[2] * 100)
            self.press(archer, held=30)
            self.frames(archer, 30)
        archer.screenshot(path=str(ARTIFACTS / "fresh-archer-fights.png"))
        warden.screenshot(path=str(ARTIFACTS / "fresh-warden-sees.png"))
        self.frames(warden, 240)
        fight = self.watched(warden)
        low, high = fight["foes"]["bandit"]["bend"]
        self.assertGreater(high - low, 0.1, "the bandit's figure moves")
        self.evidence.update({"archerSeenByWarden": [min(shot["reach"]), max(shot["reach"])], "shotsAtOnce": shot["shots"],
                              "foesSeenByWarden": fight["foes"], "banditHealth": self.health(warden, bandit["creature"]),
                              "drawn": {name: self.fighters(page) for name, page in pages.items()}})


if __name__ == "__main__":
    unittest.main(verbosity=2)
