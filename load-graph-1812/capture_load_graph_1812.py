#!/usr/bin/env python3
"""#1812 before/after evidence. Browser (WebGL 2): a dist without the picker's unit warm-up (`before`, the branch's
instrumented commit) and with it (`after`), alternated twice, each entered once Enter World is enabled and the
picker has settled a few seconds; overlay screenshots, load graph exports with every program created, and
Enter World -> playable. Native: the debug client twice against one fresh driver shader cache directory (a first and a
second launch), capturing the overlay and export after entry; the pipeline warm-up's duration is read from the export.
argv: ROOT OUT BEFORE_DIST [browser|native|all]"""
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
RESULTS = {}


def late(graph, grace=100.0):
    first = graph["summary"]["firstFrame"]
    log = graph.get("programLog") or []
    window = [p for p in log if first["enterMs"] <= p["at"] <= first["atMs"] + grace]
    families = {}
    for program in window:
        families[program["family"]] = families.get(program["family"], 0) + 1
    return len(window), families


def browser_runs():
    from playwright.sync_api import sync_playwright
    with sync_playwright() as playwright:
        for side, dist in (("before", BEFORE_DIST), ("after", ROOT / "web" / "dist"),
                           ("before2", BEFORE_DIST), ("after2", ROOT / "web" / "dist")):
            # A fresh browser per run, closed after it: memory is tight and no run shares another's caches.
            browser = playwright.chromium.launch(headless=True, args=pb.GPU_FLAGS(webgpu=True, angle="vulkan"))
            server = pb.serve_dist(directory=dist, handler=pb.Handler)
            try:
                session = pb.Session(browser, server.url, 1440, 900, 1, renderer="webgl2", entry=True)
                session.page.wait_for_timeout(6_000)
                session.page.screenshot(path=str(OUT / f"browser-webgl2-{side}-picker.png"))
                session.enter_world()
                session.page.wait_for_function("window.__valeDebug.loadingReport().playableMs !== null", timeout=180_000)
                session.page.wait_for_timeout(3_000)
                report = session.page.evaluate("window.__valeDebug.loadingReport()")
                session.page.screenshot(path=str(OUT / f"browser-webgl2-{side}-entered.png"))
                graph = report["loadGraph"]
                (OUT / f"browser-webgl2-{side}-entered.json").write_text(json.dumps(graph))
                count, families = late(graph)
                row = {"playableMs": report["playableMs"], "entryPrograms": report.get("entryPrograms"),
                       "firstFramePrograms": report.get("firstFramePrograms"), "programsByPhase": graph.get("programs"),
                       "lateBeforeFirstFrame": count, "lateByFamily": families, "pageErrors": session.errors[:3]}
                RESULTS[f"browser-{side}"] = row
                print(f"browser-{side}", json.dumps(row), flush=True)
                session.close()
            finally:
                server.shutdown()
                browser.close()


def native_runs():
    binaries = ROOT / "target" / "debug"
    with tempfile.TemporaryDirectory(prefix="mmorpg-1812-") as temporary:
        directory = Path(temporary)
        cert, key = directory / "cert.pem", directory / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-keyout", str(key), "-out", str(cert), "-sha256", "-days", "10", "-nodes",
                        "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
                       check=True, capture_output=True, timeout=15)
        key.chmod(0o600)
        shader_cache = directory / "shader-cache"
        shader_cache.mkdir()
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
                for side in ("first-launch", "second-launch"):
                    capture = OUT / f"native-{side}"
                    client_env = {k: v for k, v in os.environ.items() if not k.startswith("MMORPG_")}
                    # One fresh driver shader cache for both launches (NVIDIA's disk cache, Vulkan included).
                    client_env.update(MMORPG_LOAD_OVERLAY="1", MMORPG_LOAD_CAPTURE=str(capture),
                                      MMORPG_LOAD_CAPTURE_PICKER_FRAMES="900", MMORPG_LOAD_CAPTURE_ENTER="1",
                                      __GL_SHADER_DISK_CACHE="1", __GL_SHADER_DISK_CACHE_PATH=str(shader_cache),
                                      __GL_SHADER_DISK_CACHE_SKIP_CLEANUP="1")
                    with (OUT / f"native-{side}.log").open("w") as client_log:
                        started = time.monotonic()
                        code = subprocess.run([*command, "--frames", "3400"], cwd=ROOT, env=client_env,
                                              stdout=client_log, stderr=client_log, timeout=900).returncode
                    path = capture / "native-entered.json"
                    row = {"exit": code, "seconds": round(time.monotonic() - started, 1)}
                    if path.exists():
                        graph = json.loads(path.read_text())
                        nodes = {n["id"]: n for n in graph["nodes"]}
                        warm = nodes.get("pipeline:skinned", {})
                        first = graph["summary"]["firstFrame"]
                        row.update(warmUpMs=round((warm.get("doneMs") or 0) - (warm.get("startMs") or 0)),
                                   enterToFirstFrameMs=round(first["atMs"] - first["enterMs"]) if first and first["enterMs"] else None)
                    RESULTS[f"native-{side}"] = row
                    print(f"native-{side}", json.dumps(row), flush=True)
            finally:
                host.terminate()
                host.wait(timeout=10)


if __name__ == "__main__":
    if WHICH in ("all", "browser"):
        browser_runs()
    if WHICH in ("all", "native"):
        native_runs()
    (OUT / "results.json").write_text(json.dumps(RESULTS, indent=1))
