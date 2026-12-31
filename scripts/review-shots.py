#!/usr/bin/env python3
# /// script
# dependencies = ["playwright"]
# ///
"""Browser review shots of the current build at named poses (#864).

Serves the production bundle (`web/dist`), opens the Greyhaven Downs review scenario
(`/mmorpg/?scenario=greyhaven-downs&debug`) and saves one PNG per pose in
`scripts/review-poses.json` (or `--poses`), plus `report.json`: the time from navigation to the
HUD, the grass and ambient-animal observations, each shot's resolved pose and the page errors.

A pose is one of:
- `{"eye": [x, y, z], "target": [x, y, z]}`: a fixed camera in metres (`flyToPose`);
- `{"ambient": n, "offset": [dx, dy, dz]}`: looks at ambient animal `n`'s feet from that offset;
- `{"player": true}`: the default third-person camera behind the character.
Any pose may add `"hour": h` (0 to 24) to draw the sky and lights at that hour on either renderer
(the debug presentation time, #1530); without it the zone's own hour. `"weather": "rain.heavy"`
draws that weather at full strength (#1306) instead of the zone's own; `"clear"` draws none.

Prerequisites: build web/ (bun run build). Run from the repository root:
    uv run --with playwright scripts/review-shots.py [--out artifacts/review] [--only NAME ...]
Defaults to SwiftShader, which runs anywhere; `--gpu` renders on the host GPU instead (ANGLE
Vulkan, full Chromium), much faster where a GPU is available.
"""
from __future__ import annotations

import argparse
import http.server
import json
import sys
import time
from pathlib import Path

from playwright.sync_api import TimeoutError as PlaywrightTimeoutError, expect, sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from harness import GPU_FLAGS, ROOT, SOFTWARE_GL_FLAGS, WEBGPU_FLAGS, DistHandler, frames, serve_dist

# ANGLE over Vulkan reaches the host GPU headless; ANGLE OpenGL falls back to SwiftShader without a display.
GPU_ARGS = [*GPU_FLAGS(), "--enable-features=Vulkan"]
# Frames per shot before the capture: level-of-detail cross-fades and streamed art settle.
SETTLE_FRAMES = 60


class Server(http.server.ThreadingHTTPServer):
    request_queue_size = 128


class Handler(DistHandler):
    protocol_version = "HTTP/1.1"


def pose_camera(page, pose):
    """Points the camera for one pose and returns the eye and target used, or None for the player view."""
    if pose.get("player"):
        page.evaluate("window.__valeDebug.follow()")
        return None
    if "ambient" in pose:
        page.wait_for_function("n => (window.__valeDebug.ambient()?.animals.length ?? 0) > n", arg=pose["ambient"],
                               timeout=60_000)
        feet = page.evaluate("n => window.__valeDebug.ambient().animals[n].feet", pose["ambient"])
        target = feet
        eye = [a + b for a, b in zip(feet, pose.get("offset", [5, 2.5, 5]))]
    else:
        eye, target = pose["eye"], pose["target"]
    page.evaluate("([eye, target]) => window.__valeDebug.flyToPose(eye, target)", [eye, target])
    return {"eye": eye, "target": target}


def replay_combat(page, directory, out, renderer, only, still):
    """Submit the zone's recorded combat projections through the live client presentation; a `still`
    recording (`creature_shots`) ends on a scene without combat marks, shot once."""
    page.evaluate("""() => {
      const debug = window.__valeDebug;
      const source = debug.worldSource();
      window.combatReplay = { latest: source.latestProjection(), pending: [], connected: true };
      const replay = window.combatReplay;
      source.advance = () => replay.pending.splice(0, replay.pending.length);
      source.sendCommand = () => null;
      source.latestProjection = () => replay.latest;
      source.shown = () => ({kind: "interpolated", elapsedTicks: Infinity, ownBody: null});
      source.linkState = () => replay.connected ? "connected" : "reconnecting";
      debug.setPresentationTime(12);
    }""")
    observations = []
    counts = """renderer => renderer === "webgpu"
      ? window.__valeDebug.graphics().gpu?.combatMarkDraws ?? 0
      : window.__valeDebug.presentationFrame().effectNodes.filter(node => node.id.startsWith("fx-combat-mark-")).length"""
    for case in sorted(path for path in directory.iterdir() if path.is_dir()):
        if only and case.name not in only:
            continue
        camera = json.loads((case / "camera.json").read_text())
        recording = [list(path.read_bytes()) for path in sorted(case.glob("*.bin"))]
        page.evaluate("window.combatReplay.connected = false")
        frames(page, 2)
        page.evaluate("""([first, camera]) => {
          const debug = window.__valeDebug;
          const replay = window.combatReplay;
          replay.decoder = debug.projectionReplay();
          replay.latest = replay.decoder.decode(new Uint8Array(first));
          replay.pending = [replay.latest];
          replay.connected = true;
          debug.flyToPose(camera.eye, camera.target);
        }""", [recording[0], camera])
        frames(page, SETTLE_FRAMES)
        page.evaluate("""frames => {
          const replay = window.combatReplay;
          for (const packet of frames) {
            replay.latest = replay.decoder.decode(new Uint8Array(packet));
            replay.pending.push(replay.latest);
          }
        }""", recording[1:])
        if still:
            # A unit's art streams in once the scene shows it.
            frames(page, 5 * SETTLE_FRAMES)
            page.wait_for_function("(window.__valeDebug.graphics().gpu?.pendingArt ?? 0) === 0", timeout=60_000)
            frames(page, SETTLE_FRAMES)
            path = out / f"{renderer}-{case.name}.png"
            page.screenshot(path=str(path))
            observations.append({"name": case.name, "camera": camera, "file": path.name})
            print(f"saved {path}")
            continue
        if case.name == "miss":
            frames(page, 5)
            if page.evaluate(counts, renderer) != 0:
                raise AssertionError("A missed swing left a combat mark")
        else:
            page.wait_for_function(counts, arg=renderer, timeout=8_000)
        count = page.evaluate(counts, renderer)
        path = out / f"{renderer}-{case.name}-contact.png"
        page.screenshot(path=str(path))
        page.wait_for_function(f"renderer => !(({counts})(renderer))", arg=renderer, timeout=8_000)
        expired = out / f"{renderer}-{case.name}-expired.png"
        page.screenshot(path=str(expired))
        observations.append({"name": case.name, "camera": camera, "file": path.name,
                             "expired": expired.name, "contactDraws": count})
        print(f"saved {path}")
    if not observations:
        raise AssertionError("The chosen combat recording directory had no matching cases")
    return observations


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--poses", type=Path, default=ROOT / "scripts" / "review-poses.json")
    parser.add_argument("--out", type=Path, default=ROOT / "artifacts" / "review")
    parser.add_argument("--only", action="append", help="capture only these pose names")
    parser.add_argument("--combat-recordings", type=Path, help="directory generated by the combat mark acceptance tests")
    parser.add_argument("--still", action="store_true",
                        help="the recordings are mmorpg-client's `creature_shots` (#1962): one shot each, no combat marks")
    parser.add_argument("--renderer", choices=["webgl2", "webgpu"], default="webgl2")
    parser.add_argument("--gpu", action="store_true", help="render on the host GPU instead of SwiftShader")
    parser.add_argument("--channel", help="Playwright browser channel, e.g. chrome")
    parser.add_argument("--quality", choices=["low", "medium", "high"], default="medium",
                        help="graphics preset to draw (#1383; default medium, whatever the renderer)")
    parser.add_argument("--no-water-effects", action="store_true",
                        help="draw the water without its waves, foam and caustics (render-engine#229): the before shots")
    parser.add_argument("--no-render-effects", action="store_true",
                        help="draw without the fog's sun glow, ambient life, ambient occlusion and bloom (#1698): the before shots")
    parser.add_argument("--no-foliage-effects", action="store_true",
                        help="draw without foliage wind, backlit leaves, alpha-to-coverage and the colour grade (#1705): the before shots")
    args = parser.parse_args()
    manifest = json.loads(args.poses.read_text())
    width, height = manifest["size"]
    poses = [pose for pose in manifest["poses"] if not args.only or pose["name"] in args.only]

    server = serve_dist(handler=Handler, server_class=Server)
    args.out.mkdir(parents=True, exist_ok=True)
    report = {"poses": []}
    with sync_playwright() as playwright:
        # Full Chromium in new headless mode: the headless shell does not reach the GPU.
        hardware = args.gpu or args.renderer == "webgpu"
        channel = args.channel or ("chromium" if hardware and args.renderer != "webgpu" else None)
        flags = list(GPU_ARGS if hardware else SOFTWARE_GL_FLAGS)
        if args.renderer == "webgpu" or (args.gpu and args.combat_recordings):
            flags += WEBGPU_FLAGS
        browser = playwright.chromium.launch(channel=channel, args=flags)
        context = browser.new_context(viewport={"width": width, "height": height}, device_scale_factor=1)
        page = context.new_page()
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        started = time.monotonic()
        # One graphics preset on any renderer (#1383): SwiftShader would otherwise be suggested `low`.
        query = f"debug&quality={args.quality}&renderer={args.renderer}"
        if args.renderer != "webgpu":
            query = f"scenario=greyhaven-downs&{query}"
        page.goto(f"{server.url}?{query}")
        if args.renderer == "webgpu":
            # The review scenario forces WebGL 2 for its timeline tooling. Replay
            # over an ordinary local session to exercise the actual WebGPU client.
            try:
                expect(page.locator("#character-stage-loader")).to_be_hidden(timeout=90_000)
            except Exception:
                print(page.evaluate("window.__valeDebug.graphics()"))
                print(page.evaluate("window.__valeDebug.loadingReport()"))
                raise
            page.get_by_role("button", name="Create character", exact=True).click()
            page.get_by_role("radio", name="Warden").check()
            page.get_by_role("button", name="Continue", exact=True).click()
            page.get_by_role("button", name="Skip to name", exact=True).click()
            page.get_by_label("Name").fill("Combat Review")
            page.get_by_role("button", name="Create character", exact=True).filter(visible=True).click()
            enter = page.get_by_role("button", name="Enter World")
            expect(enter).to_be_enabled(timeout=90_000)
            enter.click()
            page.wait_for_function("window.__valeDebug.graphics()?.worldState === 'drawing'", timeout=120_000)
        expect(page.locator(".hud").first).to_be_visible(timeout=180_000)
        report["hudVisibleSeconds"] = round(time.monotonic() - started, 2)
        print(f"HUD visible after {report['hudVisibleSeconds']} s")
        if args.no_water_effects:
            page.evaluate("window.__valeDebug.setWaterEffects(false)")
        if args.no_render_effects:
            page.evaluate("window.__valeDebug.setRenderEffects(false)")
        if args.no_foliage_effects:
            page.evaluate("window.__valeDebug.setFoliageEffects(false)")
        if not args.combat_recordings or args.renderer == "webgl2":
            # Resolves once every placed kit has loaded (#1705), so no pose is shot before its art.
            page.evaluate("window.__valeDebug.fetchAllArt()")
        # Streamed art (kits, nature, ambient animals) arrives after the HUD.
        if not args.combat_recordings:
            # The WebGPU world draws the ambient animals itself and reports none to the page.
            if args.renderer == "webgpu":
                page.wait_for_function("window.__valeDebug.graphics()?.backend === 'webgpu'", timeout=120_000)
            else:
                page.wait_for_function("window.__valeDebug.ambient()?.loaded === true", timeout=120_000)
            page.wait_for_timeout(5_000)
        if args.combat_recordings:
            try:
                page.wait_for_function("backend => window.__valeDebug.graphics()?.backend === backend",
                                       arg=args.renderer, timeout=120_000)
            except Exception:
                print(page.evaluate("window.__valeDebug.graphics()"))
                raise
            report["poses"] = replay_combat(page, args.combat_recordings, args.out, args.renderer, args.only,
                                            args.still)
        else:
            # Every pose visited once first: art near a pose streams in on approach (the WebGPU
            # world decodes a level a frame), so the first visit primes what the shot draws (#1705).
            for pose in poses:
                pose_camera(page, pose)
                frames(page, SETTLE_FRAMES)
            for pose in poses:
                # A pose's `hour` draws the sky at that hour (the Pages cycle's presentation time,
                # 20 minutes a day from noon); without one, the zone's own hour.
                hour = pose.get("hour")
                seconds = None if hour is None else (hour - 12.0) % 24.0 / 24.0 * 1200.0
                page.evaluate("s => window.__valeDebug.setPresentationTime(s)", seconds)
                weather = pose.get("weather")
                page.evaluate("name => window.__valeDebug.setWeather(name)", weather)
                used = pose_camera(page, pose)
                frames(page, SETTLE_FRAMES)
                if weather:
                    # The kit loads with the first weather, and its slowest wisps live nine seconds.
                    page.wait_for_timeout(12_000)
                # WebGL 2's grass field places its blades on the main thread within a budget a
                # frame (#1760, render-engine#333): the shot waits up to a minute for every square
                # in view and records what was still pending.
                try:
                    page.wait_for_function("() => (window.__valeDebug.grass()?.pending ?? 0) === 0", timeout=60_000)
                except PlaywrightTimeoutError:
                    pass
                grass = page.evaluate("window.__valeDebug.grass()")
                frames(page, 2)
                path = args.out / f"{pose['name']}.png"
                page.screenshot(path=str(path))
                report["poses"].append({"name": pose["name"], "note": pose.get("note"), "camera": used,
                                        "file": path.name, "grass": grass})
                print(f"saved {path}")
            page.evaluate("window.__valeDebug.follow()")
            frames(page, 2)
            report["grass"] = page.evaluate("window.__valeDebug.grass()")
            ambient = page.evaluate("window.__valeDebug.ambient()")
            if ambient:
                clips = {}
                for animal in ambient["animals"]:
                    clips[animal["clip"]] = clips.get(animal["clip"], 0) + 1
                report["ambient"] = {"loaded": ambient["loaded"], "count": len(ambient["animals"]), "clips": clips,
                                     "animals": ambient["animals"]}
            else:
                report["ambient"] = None
        report["pageErrors"] = errors
        report["browser"] = browser.version
        browser.close()
    server.shutdown()
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"wrote {args.out / 'report.json'}; {len(errors)} page error(s)")
    if errors:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
