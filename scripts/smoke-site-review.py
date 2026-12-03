#!/usr/bin/env python3
"""Exercise the local site editor on real Delving Heights, with decisions in a temporary directory.

Build the World Studio binary and its frontend, fetch bundles, then
uv run --with playwright scripts/smoke-site-review.py [--binary PATH].
"""
import argparse
import hashlib
import json
import socket
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.request import urlopen

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[1]


def verify_meshes(revision):
    kit = json.loads((ROOT / "crates/mmorpg-core/content/collision/settlement-props.json").read_bytes())
    for placement in revision["diff"]["add"]["placements"]:
        x, y, z = placement["position"]
        quarter = placement["yaw"] // 16384
        for source, mesh in zip(kit["assets"][placement["asset"]], placement["collision"], strict=True):
            assert source["triangles"] == mesh["triangles"]
            for (a, b, c), vertex in zip(source["vertices"], mesh["vertices"], strict=True):
                dx, dz = [(a, c), (c, -a), (-a, -c), (-c, a)][quarter]
                assert vertex == [x + dx, y + b, z + dz]


def exercise(page, url, store):
    def handwork():
        return {p.name: hashlib.sha256(p.read_bytes()).hexdigest()
                for p in (ROOT / "content/greyhaven/dressing").glob("*.json")}

    manual = handwork()
    page.goto(url)
    page.get_by_role("link", name="Site review").click()
    page.set_default_timeout(120_000)
    api = url + "/api/sites"

    def click(name):
        with page.expect_response(lambda r: r.url == api and r.request.method == "POST", timeout=120_000) as result:
            page.get_by_role("button", name=name, exact=True).click()
        response = result.value
        assert response.ok, response.text()
        return response.json()

    def candidate(h):
        return json.loads((store / "revisions" / h / "candidate.json").read_bytes())

    expect(page.get_by_role("button", name="Bake site candidate")).to_be_enabled(timeout=120_000)
    # Test the backend gate independently of the disabled layout button.
    refused = page.request.post(api, data={"action": "bake", "stage": "layout", "version": 0}, timeout=120_000)
    assert refused.status == 422 and "Approve and lock a site" in refused.text()
    first = click("Bake site candidate")
    site = first["site"]["draft"]["hash"]
    scene = candidate(site)
    before = first["terrain"]
    assert scene["dependencies"]["terrain"] == before["terrain"]
    assert click("Reject candidate")["site"] == {"accepted": None, "draft": None}
    assert click("Bake site candidate")["site"]["draft"]["hash"] == site
    assert click("Approve and lock")["site"]["accepted"]["hash"] == site

    page.get_by_role("button", name="Local layout").click()
    first_layout = click("Bake layout candidate")
    layout_hash = first_layout["layout"]["draft"]["hash"]
    assert first_layout["site"]["accepted"]["hash"] == site and first_layout["terrain"] == before
    construction = candidate(layout_hash)
    assert construction["dependencies"]["site"] == site
    assert construction["diff"]["add"]["path"] == scene["diff"]["add"]["route"]
    assert construction["diff"]["add"]["pad"]["centre"] == scene["diff"]["add"]["site"]
    verify_meshes(construction)
    assert click("Bake layout candidate")["layout"]["draft"]["hash"] == layout_hash
    images = page.get_by_role("region", name="Candidate comparison").get_by_role("img")
    expect(images).to_have_count(2)
    urls = [img.get_attribute("src") for img in images.all()]
    pairs = [page.request.get(url + path).body() for path in urls]
    assert all(data.startswith(b"\x89PNG") for data in pairs) and pairs[0] != pairs[1]
    assert click("Approve and lock")["layout"]["accepted"]["hash"] == layout_hash

    page.get_by_role("button", name="Site and route").click()
    page.get_by_label("Travel target (m)").fill("40")
    reroll = click("Reroll this layer")
    assert reroll["site"]["accepted"]["hash"] == site and reroll["site"]["draft"]["hash"] != site
    assert reroll["layout"]["accepted"]["stale"] is None
    changed = click("Replace locked revision")
    assert changed["layout"]["accepted"]["hash"] == layout_hash
    assert "site" in changed["layout"]["accepted"]["stale"]
    assert candidate(site) == scene and changed["terrain"] == before
    assert handwork() == manual
    page.reload()
    expect(page.get_by_text("Locked layout needs review.", exact=False)).to_be_visible(timeout=120_000)
    print(f"Disposable review passed: terrain {before['terrain']}, site {site}, layout {layout_hash}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/mmorpg-world-studio")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp, sync_playwright() as pw:
        repo = Path(temp)
        for directory in ("crates", "content"):
            (repo / directory).symlink_to(ROOT / directory, target_is_directory=True)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        url = f"http://127.0.0.1:{port}"
        process = subprocess.Popen([args.binary.resolve(), "--repo", repo, "serve", "--port", str(port)])
        try:
            for _ in range(100):
                try:
                    with urlopen(url + "/api/state", timeout=1):
                        break
                except OSError:
                    if process.poll() is not None:
                        raise RuntimeError("World Studio exited during startup")
                    time.sleep(0.1)
            browser = pw.chromium.launch()
            exercise(browser.new_page(), url, repo / "artifacts/studio/sites")
            browser.close()
        finally:
            process.terminate()
            process.wait(timeout=10)


if __name__ == "__main__":
    main()
