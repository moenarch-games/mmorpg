#!/usr/bin/env python3
"""#1810 evidence: the load graph overlay and its JSON export at the picker and after Enter World,
in WebGL2 and WebGPU (built web/dist) and natively (debug mmorpg-client against a local zone host)."""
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
OUT.mkdir(parents=True, exist_ok=True)
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts" / "lib"))
spec = importlib.util.spec_from_file_location("profile_browser", ROOT / "scripts" / "profile-browser.py")
pb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pb)
from harness import free_port, host_env  # noqa: E402

pb.QUALITY_QUERY = "&loading"
GRAPH = "window.__valeDebug.loadingReport().loadGraph"


def shoot(session, name):
    session.page.wait_for_timeout(1_200)  # the overlay redraws four times a second
    session.page.screenshot(path=str(OUT / f"{name}.png"))
    graph = session.page.evaluate(GRAPH)
    (OUT / f"{name}.json").write_text(json.dumps(graph, indent=1))
    summary = graph["summary"] if graph else None
    print(name, json.dumps({"tiers": [(t["tier"], t["done"], t["nodes"]) for t in summary["tiers"]],
                            "findings": len(summary["findings"]),
                            "firstFrame": summary["firstFrame"]["blockers"][:6] if summary["firstFrame"] else None}))


def browser_runs():
    from playwright.sync_api import sync_playwright
    server = pb.serve_dist(handler=pb.Handler)
    try:
        with sync_playwright() as playwright:
            args = pb.GPU_FLAGS(webgpu=True, angle="vulkan")
            browser = playwright.chromium.launch(headless=True, args=args)
            for renderer in ("webgl2", "webgpu"):
                session = pb.Session(browser, server.url, 1440, 900, 1, renderer=renderer, entry=True)
                try:
                    session.page.wait_for_timeout(4_000)
                    shoot(session, f"browser-{renderer}-picker")
                    session.enter_world()
                    session.page.wait_for_function("window.__valeDebug.loadingReport().playableMs !== null", timeout=120_000)
                    session.page.wait_for_timeout(5_000)
                    shoot(session, f"browser-{renderer}-entered")
                    print(renderer, "page errors", session.errors[:3])
                finally:
                    session.close()
            browser.close()
    finally:
        server.shutdown()


def native_runs():
    binaries = ROOT / "target" / "debug"
    with tempfile.TemporaryDirectory(prefix="mmorpg-1810-") as temporary:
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
                client_env = {k: v for k, v in os.environ.items() if not k.startswith("MMORPG_")}
                client_env.update(MMORPG_LOAD_OVERLAY="1", MMORPG_LOAD_CAPTURE=str(OUT))
                for name, extra in (("picker", ["--frames", "300"]), ("entered", ["--class", "warden", "--frames", "6000"])):
                    with (OUT / f"native-{name}.log").open("w") as client_log:
                        started = time.monotonic()
                        code = subprocess.run([*command, *extra], cwd=ROOT, env=client_env, stdout=client_log,
                                              stderr=client_log, timeout=900).returncode
                        print("native", name, "exit", code, round(time.monotonic() - started, 1), "s")
                        if name == "entered" and (OUT / "native-entered.png").exists():
                            break
            finally:
                host.terminate()
                host.wait(timeout=10)
    for name in ("native-picker", "native-entered"):
        path = OUT / f"{name}.json"
        if path.exists():
            summary = json.loads(path.read_text())["summary"]
            print(name, json.dumps({"tiers": [(t["tier"], t["done"], t["nodes"]) for t in summary["tiers"]],
                                    "findings": len(summary["findings"]),
                                    "firstFrame": summary["firstFrame"]["blockers"][:6] if summary["firstFrame"] else None}))


if __name__ == "__main__":
    which = sys.argv[3] if len(sys.argv) > 3 else "all"
    if which in ("all", "browser"):
        browser_runs()
    if which in ("all", "native"):
        native_runs()
