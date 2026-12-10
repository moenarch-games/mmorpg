#!/usr/bin/env python3
"""#1811 before/after evidence. Browser: a dist built from main (`before`) and from the branch (`after`), WebGL 2 and
WebGPU, each entered as soon as Enter World is enabled. Native (branch binary): entered after 2 picker frames (the
zone barely started preparing, as main prepares it only at Enter World) and after 1500 picker frames (prepared on the
stage). Writes overlay screenshots and load graph exports, and prints Enter World -> first world frame per run."""
import importlib.util
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(sys.argv[1]).resolve()
OUT = Path(sys.argv[2]).resolve()
BEFORE_DIST = Path(sys.argv[3]).resolve()
WHICH = sys.argv[4] if len(sys.argv) > 4 else "all"
OUT.mkdir(parents=True, exist_ok=True)
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts" / "lib"))
spec = importlib.util.spec_from_file_location("profile_browser", ROOT / "scripts" / "profile-browser.py")
pb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pb)
from harness import free_port, host_env  # noqa: E402

pb.QUALITY_QUERY = "&loading"
GRAPH = "window.__valeDebug.loadingReport().loadGraph"
RESULTS = {}


def summarise(name, graph, playable=None):
    summary = graph["summary"] if graph else None
    if not summary:
        print(name, "no graph")
        return
    first = summary["firstFrame"]
    tiers = {t["tier"]: (t["done"], t["nodes"]) for t in summary["tiers"]}
    row = {"tiers": tiers, "findings": len(summary["findings"]),
           "enterToFirstFrameMs": round(first["atMs"] - first["enterMs"]) if first and first["enterMs"] is not None else None,
           "playableMs": playable,
           "blockers": [(b["id"], round(b["ms"])) for b in first["blockers"][:6]] if first else None,
           "entryMissing": len(first["entryMissing"]) if first else None}
    RESULTS[name] = row
    print(name, json.dumps(row))


def shoot(session, name, playable=None):
    session.page.wait_for_timeout(1_200)
    session.page.screenshot(path=str(OUT / f"{name}.png"))
    graph = session.page.evaluate(GRAPH)
    (OUT / f"{name}.json").write_text(json.dumps(graph))
    summarise(name, graph, playable)


def browser_runs():
    from playwright.sync_api import sync_playwright
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(headless=True, args=pb.GPU_FLAGS(webgpu=True, angle="vulkan"))
        for side, dist in (("before", BEFORE_DIST), ("after", ROOT / "web" / "dist"),
                           ("before2", BEFORE_DIST), ("after2", ROOT / "web" / "dist")):
            server = pb.serve_dist(directory=dist, handler=pb.Handler)
            try:
                for renderer in ("webgl2", "webgpu"):
                    session = pb.Session(browser, server.url, 1440, 900, 1, renderer=renderer, entry=True)
                    try:
                        shoot(session, f"browser-{renderer}-{side}-picker")
                        session.enter_world()
                        session.page.wait_for_function("window.__valeDebug.loadingReport().playableMs !== null", timeout=180_000)
                        playable = session.page.evaluate("window.__valeDebug.loadingReport().playableMs")
                        session.page.wait_for_timeout(4_000)
                        shoot(session, f"browser-{renderer}-{side}-entered", playable)
                        if session.errors:
                            print(renderer, side, "page errors", session.errors[:3])
                    finally:
                        session.close()
            finally:
                server.shutdown()
        browser.close()


def native_runs():
    binaries = ROOT / "target" / "debug"
    with tempfile.TemporaryDirectory(prefix="mmorpg-1811-") as temporary:
        directory = Path(temporary)
        cert, key = directory / "cert.pem", directory / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-keyout", str(key), "-out", str(cert), "-sha256", "-days", "10", "-nodes",
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
                       check=True, capture_output=True, timeout=15)
        key.chmod(0o600)
        port, status = free_port(socket.SOCK_DGRAM), free_port(socket.SOCK_STREAM)
        env = {k: v for k, v in os.environ.items() if not k.startswith("MMORPG_")}
        env.update(host_env(cert=cert, key=key, port=port, status_port=status, drain_grace_ms=20))
        with (OUT / "native-host.log").open("w") as log:
            host = subprocess.Popen([str(binaries / "mmorpg-zone-host")], cwd=ROOT, env=env, stdout=log, stderr=log)
            try:
                deadline = time.monotonic() + 30
                while True:
                    try:
                        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(
                                f"http://127.0.0.1:{status}/readyz", timeout=0.5) as response:
                            if response.status == 200:
                                break
                    except OSError:
                        pass
                    if time.monotonic() > deadline:
                        raise TimeoutError("zone host never ready")
                    time.sleep(0.1)
                command = [str(binaries / "mmorpg-client"), "--url", f"https://127.0.0.1:{port}/game/matches/zone-1",
                           "--certificate", str(cert)]
                for side, frames in (("immediate", 2), ("prepared", 1500), ("immediate2", 2), ("prepared2", 1500)):
                    capture = OUT / f"native-{side}"
                    client_env = {k: v for k, v in os.environ.items() if not k.startswith("MMORPG_")}
                    client_env.update(MMORPG_LOAD_OVERLAY="1", MMORPG_LOAD_CAPTURE=str(capture),
                                      MMORPG_LOAD_CAPTURE_PICKER_FRAMES=str(frames), MMORPG_LOAD_CAPTURE_ENTER="1")
                    with (OUT / f"native-{side}.log").open("w") as client_log:
                        started = time.monotonic()
                        code = subprocess.run([*command, "--frames", str(frames + 2400)], cwd=ROOT, env=client_env,
                                              stdout=client_log, stderr=client_log, timeout=900).returncode
                    print("native", side, "exit", code, round(time.monotonic() - started, 1), "s")
                    path = capture / "native-entered.json"
                    if path.exists():
                        summarise(f"native-{side}", json.loads(path.read_text()))
            finally:
                host.terminate()
                host.wait(timeout=10)


if __name__ == "__main__":
    if WHICH in ("all", "browser"):
        browser_runs()
    if WHICH in ("all", "native"):
        native_runs()
    (OUT / "results.json").write_text(json.dumps(RESULTS, indent=1))
