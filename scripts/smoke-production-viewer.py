#!/usr/bin/env python3
"""Real Chromium against the Production Studio 3D review (#1435, docs/PRODUCTION_STUDIO.md).

Starts `production-studio serve --dev` like `scripts/smoke-production-studio.py`, submits candidate
folders with the game's geometry export (#1434) as the development producer and drives the viewer as
the development reviewer: the common frame and game shapes, forced and automatic LOD at the near,
switch and far distances, the shared timeline of both panes (play, frame steps, scrub, the strike's
contact frame), independent overlay toggles, findings for the deliberately mismatched barrel, and a
comment anchored to the current view that shows that view again. Screenshots and `report.json` land
in `--out`.

Prerequisites, from the repository root:
  cargo build -p production-studio --locked
  (cd crates/production-studio/frontend && bun install --frozen-lockfile && bun run build)
  cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --out artifacts/geometry
  # optional humanoid candidate, from the fetched bundle (scripts/fetch-bundles.sh):
  (cd crates/production-studio/frontend && bun scripts/review-fixtures.ts --ranger ../../../web/public/characters/humanoid.ranger.male --out ../../../artifacts/ranger-candidate)
Run:
  uv run --with playwright scripts/smoke-production-viewer.py --geometry artifacts/geometry/gameplay-geometry.json \
      [--ranger artifacts/ranger-candidate] --out artifacts/production-viewer
"""
from __future__ import annotations

import argparse
import importlib.util
import json
import sys
import tempfile
from pathlib import Path

from playwright.sync_api import Page, expect, sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from harness import ROOT, SOFTWARE_GL_FLAGS

_spec = importlib.util.spec_from_file_location("smoke_studio", ROOT / "scripts/smoke-production-studio.py")
smoke = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(smoke)  # type: ignore[union-attr]

FIXTURES = ROOT / "crates/production-studio/fixtures/candidates"


def submit(studio, folder: Path, geometry: bytes) -> int:
    """A candidate folder as the producer submits it: its files by digest and the studio manifest."""
    candidate = json.loads((folder / "candidate.json").read_text())
    artifacts = [studio.upload("mmorpg", a["path"], (folder / a["path"]).read_bytes(), a["mediaType"]) for a in candidate["artifacts"]]
    manifest = {
        "schema": "production-studio/candidate/1",
        "asset": candidate["logicalAssetId"],
        "candidate": studio.upload("mmorpg", "candidate.json", (folder / "candidate.json").read_bytes(), "application/json"),
        "artifacts": artifacts,
        "game_revision": json.loads(geometry)["game"]["revision"],
        "geometry_export": studio.upload("mmorpg", "gameplay-geometry.json", geometry, "application/json"),
        "review_config": {"cameras": ["game", "orbit"]},
        "technical": [{"name": c["id"], "status": "pass" if c["status"] in ("pass", "waived") else "fail"} for c in candidate["technicalChecks"]],
    }
    status, answer = studio.call("POST", "/projects/mmorpg/tasks", manifest)
    assert status == 201, answer
    return answer["task"]


def ready(page: Page) -> dict:
    # Polled from here: the studio's CSP refuses the string eval wait_for_function uses.
    for _ in range(600):
        if page.evaluate("Boolean(window.__productionReview && window.__productionReview.ready)"):
            page.wait_for_timeout(300)
            return snap(page)
        problem = page.locator(".review3d .problem")
        if problem.count():
            raise SystemExit(f"the viewer refused: {problem.first.inner_text()}")
        page.wait_for_timeout(100)
    raise SystemExit("the viewer did not become ready")


def snap(page: Page) -> dict:
    return page.evaluate("window.__productionReview.snapshot()")


def findings(page: Page) -> list[dict]:
    return page.evaluate("window.__productionReview.findings()")


def shoot(page: Page, out: Path, name: str) -> None:
    page.wait_for_timeout(250)
    page.locator(".stage").screenshot(path=out / f"{name}.png")


def zoomed(page: Page, out: Path, name: str) -> None:
    """The far view through a narrow field of view: the same distance and level, its silhouette readable."""
    fov = page.locator('input[aria-label="Field of view"]')
    before = snap(page)
    fov.fill("8")
    after = snap(page)
    assert after["panes"][1]["lod"] == before["panes"][1]["lod"] and after["camera"]["fov"] == 8, (before, after)
    shoot(page, out, name)
    fov.fill("50")


def tall(page: Page, selector: str, path: Path) -> None:
    """A whole readout, however long: the task view scrolls inside its own pane."""
    size = page.viewport_size
    page.set_viewport_size({"width": size["width"], "height": 3200})
    page.locator(selector).screenshot(path=path)
    page.set_viewport_size(size)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, default=ROOT / "artifacts/production-viewer")
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/production-studio")
    parser.add_argument("--frontend", type=Path, default=ROOT / "crates/production-studio/frontend/dist")
    parser.add_argument("--geometry", type=Path, required=True, help="gameplay-geometry.json from export-gameplay-geometry")
    parser.add_argument("--ranger", type=Path, help="humanoid candidate folder from review-fixtures.ts --ranger")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    geometry = args.geometry.read_bytes()
    report: dict = {"passed": []}

    def step(name: str) -> None:
        report["passed"].append(name)
        print(f"- {name}", flush=True)

    with tempfile.TemporaryDirectory() as data, sync_playwright() as playwright:
        studio = smoke.Studio(args.binary, Path(data), args.frontend)
        studio.start()
        browser = playwright.chromium.launch(args=[*SOFTWARE_GL_FLAGS, "--ignore-gpu-blocklist"])
        try:
            barrel = submit(studio, FIXTURES / "barrel", geometry)
            mismatched = submit(studio, FIXTURES / "barrel-mismatched", geometry)
            ranger = submit(studio, args.ranger, geometry) if args.ranger else None
            step("producer submitted the barrel, the mismatched barrel" + (" and the Ranger" if ranger else ""))

            page = browser.new_page(viewport={"width": 1500, "height": 1300})
            errors: list[str] = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            smoke.sign_in(page, studio, studio.reviewer, f"#/mmorpg/tasks/{barrel}")

            # Transforms: the game's shapes in the review frame, the candidate's proxies on them.
            s = ready(page)
            assert s["camera"]["kind"] == "game" and s["camera"]["fov"] == 50, s["camera"]
            for pane in s["panes"]:
                assert pane["visible"]["game-proxy"] and pane["visible"]["game-collision"] and pane["visible"]["candidate-collision"], pane
            bounds = s["bounds"]
            for side in ("min", "max"):
                assert all(abs(a - b) < 0.01 for a, b in zip(bounds["candidate-collision"][side], bounds["game-proxy"][side])), bounds
            barrel_findings = findings(page)
            coincide = {f["what"]: f["status"] for f in barrel_findings if f["layer"] in ("game-proxy", "game-collision") and f["status"] != "info"}
            assert coincide == {"candidate proxies ↔ game authored proxy": "match", "candidate proxies ↔ simulated mesh (unplaced)": "match"}, coincide
            expect(page.locator(".frame-steps")).to_contain_text("100 units = 1 m")
            expect(page.locator(".checks-list").first).to_contain_text("matches the studio and candidate manifests")
            step("the barrel's proxies match the game's authored proxy and its unplaced simulated mesh in the common frame")

            # Automatic LOD at matched distances, then forced LOD.
            lods = {}
            for preset in ("Near", "Switch", "Far"):
                page.get_by_role("button", name=preset, exact=False).filter(has_text=preset).first.click()
                s = snap(page)
                lods[preset] = s["panes"][1]["lod"]
                assert s["panes"][0]["lod"] == 0
                shoot(page, args.out, f"barrel-{preset.lower()}")
            assert lods == {"Near": 0, "Switch": 1, "Far": 1}, lods
            zoomed(page, args.out, "barrel-far-fov8")
            page.get_by_role("radio", name="LOD0").click()
            assert snap(page)["panes"][1]["lod"] == 0
            shoot(page, args.out, "barrel-far-forced-lod0")
            page.get_by_role("radio", name="Auto").click()
            assert snap(page)["panes"][1]["lod"] == 1
            step("automatic LOD switches between the near, switch and far distances; forcing LOD0 holds it at far")

            # Independent overlays.
            box = page.locator('input[data-layer="game-collision"]')
            box.uncheck()
            s = snap(page)
            assert all(not p["visible"]["game-collision"] and p["visible"]["game-proxy"] and p["visible"]["candidate-collision"] for p in s["panes"]), s
            page.locator('input[data-layer="wireframe"]').check()
            assert all(p["visible"]["wireframe"] for p in snap(page)["panes"])
            box.check()
            page.locator('input[data-layer="wireframe"]').uncheck()
            assert all(p["visible"]["game-collision"] and not p["visible"]["wireframe"] for p in snap(page)["panes"])
            step("overlay layers toggle independently in both panes")

            # The deliberately mismatched barrel.
            page.goto(f"{studio.url}/#/mmorpg/tasks/{mismatched}")
            ready(page)
            bad = [f for f in findings(page) if f["status"] == "mismatch"]
            assert {f["what"] for f in bad} == {"candidate proxies ↔ game authored proxy", "candidate proxies ↔ simulated mesh (unplaced)"}, bad
            expect(page.locator("table.findings")).to_contain_text("mismatch")
            page.get_by_role("radio", name="Orbit").click()
            page.get_by_role("button", name="Side").click()
            shoot(page, args.out, "barrel-mismatched")
            tall(page, ".readouts", args.out / "barrel-mismatched-findings.png")
            report["mismatched"] = bad
            step("the mismatched barrel's proxies are reported as mismatches, and nothing else changes")

            if ranger:
                page.goto(f"{studio.url}/#/mmorpg/tasks/{ranger}")
                s = ready(page)
                assert s["timeline"]["mode"] == "game" and s["timeline"]["state"] == "attack", s["timeline"]
                page.get_by_role("button", name="Contact frame").click()
                s = snap(page)
                contact = json.loads(geometry)["checks"]["contactTick"]
                assert s["sample"].startswith("attack-"), s
                expect(page.locator(".pane-time")).to_contain_text(f"tick {contact} (contact)")
                # Transforms: the game camera is the export's at this sample, the figure stands on the
                # stage's ground and the body shapes are where the zone has them, relative to the feet.
                exported = json.loads(geometry)
                at = next(x for x in exported["subjects"][0]["samples"] if x["id"] == s["sample"])
                eye = [e - f for e, f in zip(at["camera"]["eyeMetres"], at["presentation"]["rootFeetMetres"])]
                assert max(abs(a - b) for a, b in zip(s["camera"]["position"], eye)) < 0.01, (s["camera"], eye)
                assert abs(s["bounds"]["mesh"]["min"][1]) < 0.03, s["bounds"]["mesh"]
                assert s["bounds"]["game-collision"] == {"min": [-0.3, 0, -0.3], "max": [0.3, 1.8, 0.3]}, s["bounds"]
                report["rangerContact"] = s
                left, right = s["panes"]
                assert left["clip"] == right["clip"] == "Dagger_Stab_R", s["panes"]
                assert left["actionTime"] == right["actionTime"] and left["actionTime"] is not None, s["panes"]
                shoot(page, args.out, "ranger-contact-game-camera")
                page.locator('input[data-layer="rig"]').check()
                page.get_by_role("radio", name="Orbit").click()
                page.get_by_role("button", name="Side").click()
                page.locator('input[aria-label="Camera distance"]').fill(str(__import__("math").log(3.2)))
                shoot(page, args.out, "ranger-contact-side")
                before = snap(page)["panes"][1]["time"]
                page.get_by_role("button", name="Next frame").click()
                s = snap(page)
                assert abs(s["panes"][1]["time"] - before - 1 / 60) < 1e-3, (before, s["panes"][1]["time"])
                assert s["panes"][0]["actionTime"] == s["panes"][1]["actionTime"]
                page.get_by_role("button", name="Play", exact=True).click()
                page.wait_for_timeout(500)
                page.get_by_role("button", name="Pause", exact=True).click()
                s = snap(page)
                assert s["panes"][0]["actionTime"] == s["panes"][1]["actionTime"], s["panes"]
                page.get_by_label("Timeline source").select_option("clip:Run_Fwd_Loop")
                page.get_by_label("Scrub").fill("0.3")
                s = snap(page)
                assert s["panes"][0]["clip"] == s["panes"][1]["clip"] == "Run_Fwd_Loop" and abs(s["panes"][1]["time"] - 0.3) < 0.02, s["panes"]
                step("both panes play the same clip at the same time through the contact frame, frame steps, play and scrub")

                page.get_by_label("Timeline source").select_option("state:attack")
                page.get_by_role("button", name="Contact frame").click()
                page.get_by_role("radio", name="Game").click()
                for preset in ("Near", "Switch", "Far"):
                    page.get_by_role("button", name=preset, exact=False).filter(has_text=preset).first.click()
                    shoot(page, args.out, f"ranger-{preset.lower()}")
                    report.setdefault("rangerLods", {})[preset] = snap(page)["panes"][1]["lod"]
                assert report["rangerLods"] == {"Near": 0, "Switch": 1, "Far": 1}, report["rangerLods"]
                zoomed(page, args.out, "ranger-far-fov8")
                report["ranger"] = findings(page)
                sockets = [f for f in report["ranger"] if f["layer"] == "sockets"]
                assert sockets and all(f["status"] == "match" for f in sockets), sockets
                assert not [f for f in report["ranger"] if f["status"] == "mismatch"], report["ranger"]
                tall(page, ".readouts", args.out / "ranger-findings.png")
                step("the Ranger's LOD chain at the near, switch and far game-camera distances")

            # A comment anchored to this view, shown again from the comment.
            page.get_by_role("radio", name="LOD1").click()
            page.get_by_role("radio", name="Orbit").click()
            page.get_by_role("button", name="Front").click()
            want = snap(page)
            page.get_by_role("button", name="Comment on this view").click()
            page.locator("#comment-body").fill("The far LOD loses the hoops; see this view.")
            assert page.get_by_label("LOD", exact=True).input_value() == "1"
            assert page.get_by_label("Camera", exact=True).input_value().startswith("orbit d=")
            page.get_by_role("button", name="Add comment").click()
            comment = page.locator("ul.comments li").last
            expect(comment).to_contain_text("LOD 1")
            expect(comment).to_contain_text("camera orbit")
            page.get_by_role("radio", name="Auto").click()
            page.get_by_role("radio", name="Game").click()
            comment.get_by_role("button", name="Show in 3D").click()
            got = snap(page)
            assert got["panes"][1]["lod"] == 1 and got["camera"]["kind"] == "orbit", got
            assert abs(got["camera"]["distance"] - want["camera"]["distance"]) < 0.1, (got["camera"], want["camera"])
            assert abs(got["timeline"]["time"] - want["timeline"]["time"]) < 0.002, (got["timeline"], want["timeline"])
            page.screenshot(path=args.out / "comment-anchor.png", full_page=False)
            step("a comment anchors the LOD, camera, time and overlays, and shows that view again")

            report["errors"] = errors
            assert not errors, errors
        finally:
            browser.close()
            studio.stop()

    (args.out / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(f"passed {len(report['passed'])} steps; screenshots and report.json in {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
