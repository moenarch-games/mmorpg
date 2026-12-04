#!/usr/bin/env python3
"""Real Chromium against one existing Production Studio review, read-only (#1536, docs/PRODUCTION_STUDIO.md).

Opens a task's 3D review on a running studio, local or hosted, with a token that may read the project
(a producer's is enough; nothing is claimed, commented or decided) and checks what a reviewer of a
composite figure such as the dressed Ranger needs: the export subject is bound, the timeline offers the
game's states and the candidate's clips beyond the bind pose, both panes play the same clip at the same
time through play, frame steps, speed, scrub and forced LOD switches, and every overlay layer is either
drawn in both panes and toggles independently, or is disabled and names why. Screenshots of non-bind
poses with the overlays and `report.json` land in `--out`.

Run:
  uv run --with playwright scripts/check-production-review.py --url https://moenarch.com/production-studio \
      --task 1 --token-file ~/.config/production-studio/mmorpg-producer.token --out artifacts/production-review
"""
from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

from playwright.sync_api import Page, expect, sync_playwright

ROOT = Path(__file__).resolve().parent.parent
CANDIDATE_LAYERS = ("mesh", "wireframe", "rig", "sockets", "candidate-collision", "game-sockets")
GAME_LAYERS = ("game-proxy", "game-collision", "combat")
REVIEWED = ("sockets", "candidate-collision", "game-sockets", "game-proxy", "game-collision", "combat")


def ready(page: Page) -> dict:
    # Polled from here: the studio's CSP refuses the string eval wait_for_function uses.
    for _ in range(3000):
        if page.evaluate("Boolean(window.__productionReview && window.__productionReview.ready)"):
            page.wait_for_timeout(300)
            return snap(page)
        problem = page.locator(".review3d .problem[role=alert]")
        if problem.count():
            raise SystemExit(f"the viewer refused: {problem.first.inner_text()}")
        page.wait_for_timeout(100)
    review = page.locator(".review3d")
    raise SystemExit("the viewer did not become ready: " + (review.first.inner_text()[:600] if review.count() else page.inner_text("body")[:600]))


def snap(page: Page) -> dict:
    return page.evaluate("window.__productionReview.snapshot()")


def layers(page: Page) -> dict[str, dict]:
    return {layer["id"]: layer for layer in page.evaluate("window.__productionReview.layers()")}


def shoot(page: Page, out: Path, name: str) -> None:
    page.wait_for_timeout(300)
    page.locator(".stage").screenshot(path=out / f"{name}.png")


def synchronized(s: dict) -> None:
    left, right = s["panes"]
    assert left["clip"] == right["clip"] and left["clip"], s["panes"]
    assert left["actionTime"] is not None and left["actionTime"] == right["actionTime"], s["panes"]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--url", required=True, help="the studio's root, e.g. http://127.0.0.1:8738")
    parser.add_argument("--project", default="mmorpg")
    parser.add_argument("--task", type=int, required=True)
    parser.add_argument("--revision", type=int, help="default: the latest")
    parser.add_argument("--token-file", type=Path, required=True, help="a token that may read the project")
    parser.add_argument("--out", type=Path, default=ROOT / "artifacts/production-review")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    url = args.url.rstrip("/")
    token = args.token_file.expanduser().read_text().strip()
    report: dict = {"url": url, "task": args.task, "passed": []}

    def step(name: str) -> None:
        report["passed"].append(name)
        print(f"- {name}", flush=True)

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"])
        try:
            page = browser.new_page(viewport={"width": 1500, "height": 1300})
            errors: list[str] = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.goto(f"{url}/#token={token}")
            expect(page.get_by_role("heading", name="Production Studio")).to_be_visible()
            link = f"#/{args.project}/tasks/{args.task}" + (f"/r/{args.revision}" if args.revision else "")
            page.goto(f"{url}/{link}")
            s = ready(page)
            states = layers(page)
            report["layers"] = states
            frame = page.locator(".frame-steps").inner_text()
            report["commonFrame"] = frame
            assert "no subject" not in frame and "game layers are not shown" not in frame, frame
            assert states["game-collision"]["status"] == "shown", states["game-collision"]
            step("the export subject is bound: " + next(line for line in frame.splitlines() if "subject" in line))

            # The timeline: the game's states and the candidate's clips, not only the bind pose.
            source = page.get_by_label("Timeline source")
            options = source.locator("option").evaluate_all("(all) => all.map((o) => o.value)")
            clips = [o[len("clip:"):] for o in options if o.startswith("clip:") and o != "clip:"]
            games = [o[len("state:"):] for o in options if o.startswith("state:")]
            report["timeline"] = {"states": games, "clips": len(clips)}
            assert games and clips, options
            assert s["timeline"]["mode"] == "game", s["timeline"]
            expect(page.locator(".pane-time")).not_to_contain_text("bind pose")
            synchronized(s)
            step(f"the timeline offers {len(games)} game states and {len(clips)} candidate clips; it opens on game state {s['timeline']['state']}")

            # Every overlay is drawn in both panes and toggles alone, or is disabled with its reason.
            for layer, state in states.items():
                box = page.locator(f'input[data-layer="{layer}"]')
                if state["status"] != "shown":
                    assert box.is_disabled() and not box.is_checked(), layer
                    assert state["reason"], state
                    expect(page.locator(f'[data-layer-id="{layer}"] .layer-reason')).to_have_text(state["reason"])
                    continue
                box.check()
                on = snap(page)
                assert all(pane["visible"].get(layer) for pane in on["panes"]), (layer, on["panes"])
                box.uncheck()
                off = snap(page)
                assert all(not pane["visible"].get(layer) for pane in off["panes"]), (layer, off["panes"])
                others = [other for other, st in states.items() if other != layer and st["status"] == "shown"]
                assert all(on["panes"][1]["visible"].get(o) == off["panes"][1]["visible"].get(o) for o in others), layer
                if layer != "wireframe":
                    box.check()
            report["layersReviewed"] = {layer: states[layer]["status"] for layer in REVIEWED}
            step("overlays: " + ", ".join(f"{layer} {states[layer]['status']}" for layer in REVIEWED))

            # The strike's contact frame with the overlays, in the game camera and from the side.
            contact = page.get_by_role("button", name="Contact frame")
            if contact.count():
                source.select_option("state:attack")
                contact.click()
                s = snap(page)
                synchronized(s)
                expect(page.locator(".pane-time")).to_contain_text("(contact)")
                shoot(page, args.out, "attack-contact-game-camera")
                page.get_by_role("radio", name="Orbit").click()
                page.get_by_role("button", name="Side").click()
                page.locator('input[aria-label="Camera distance"]').fill(str(math.log(3.2)))
                shoot(page, args.out, "attack-contact-side")
                report["contact"] = {"sample": s["sample"], "panes": s["panes"], "bounds": s["bounds"]}
                step(f"the contact frame ({s['sample']}, {s['panes'][1]['clip']} at {s['panes'][1]['actionTime']} s) in both panes")

            # Play, speed, frame steps and scrub drive both panes; forced levels keep the clip and time.
            before = snap(page)["timeline"]["time"]
            page.get_by_role("button", name="Next frame").click()
            s = snap(page)
            assert abs(s["timeline"]["time"] - before - 1 / 60) < 1e-3 or s["timeline"]["time"] < before, (before, s["timeline"])
            synchronized(s)
            page.get_by_label("Speed").select_option("0.25")
            page.get_by_role("button", name="Play", exact=True).click()
            page.wait_for_timeout(600)
            page.get_by_role("button", name="Pause", exact=True).click()
            s = snap(page)
            assert s["timeline"]["speed"] == 0.25 and s["timeline"]["time"] != before, s["timeline"]
            synchronized(s)
            page.get_by_label("Speed").select_option("1")
            clip = next((c for c in ("Run_Fwd_Loop", "Walk_Loop", "Idle_Loop") if c in clips), clips[0])
            source.select_option(f"clip:{clip}")
            page.get_by_label("Scrub").fill("0.3")
            s = snap(page)
            assert s["panes"][0]["clip"] == s["panes"][1]["clip"] == clip and abs(s["panes"][1]["time"] - 0.3) < 0.02, s["panes"]
            # The game layers follow the clip: the sample that plays it, never a stale strike of another state.
            assert not s["sample"] or not s["sample"].startswith("attack-") or clip.startswith("Dagger"), s["sample"]
            report["clipSample"] = s["sample"]
            synchronized(s)
            for lod in [o.inner_text() for o in page.get_by_role("radiogroup", name="Candidate LOD").get_by_role("radio").all()][1:]:
                page.get_by_role("radio", name=lod, exact=True).click()
                forced = snap(page)
                assert f"LOD{forced['panes'][1]['lod']}" == lod, (lod, forced["panes"][1])
                assert forced["panes"][1]["clip"] == clip and forced["panes"][1]["actionTime"] == s["panes"][1]["actionTime"], (lod, forced["panes"])
                shoot(page, args.out, f"clip-{clip}-{lod.lower()}")
            page.get_by_role("radio", name="Auto").click()
            step(f"play at 0.25×, frame steps and scrub keep both panes on one clock; {clip} at 0.3 s holds across the forced levels")

            for state in [g for g in games if g != "attack"][:2]:
                source.select_option(f"state:{state}")
                page.get_by_label("Scrub").fill("0.15")
                s = snap(page)
                synchronized(s)
                shoot(page, args.out, f"state-{state}")
            page.locator(".overlays").screenshot(path=args.out / "overlay-layers.png")
            page.locator(".frame-steps").screenshot(path=args.out / "common-frame.png")

            report["errors"] = errors
            assert not errors, errors
        finally:
            browser.close()

    (args.out / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(f"passed {len(report['passed'])} steps; screenshots and report.json in {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
