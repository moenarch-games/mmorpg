#!/usr/bin/env python3
"""#1837 evidence: the native client's pipeline warm-up, from the load graph export, on launches with the NVIDIA
driver's own disk shader cache off (`__GL_SHADER_DISK_CACHE=0`): cold without the pipeline cache
(`MMORPG_PIPELINE_CACHE=off`), then a first launch that writes the cache into a fresh directory, then a second launch
that reads it. Each launch enters after 600 picker frames and captures the overlay and export 240 world frames in.
argv: ROOT OUT"""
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
sys.path.insert(0, str(ROOT / "scripts" / "lib"))
from harness import free_port, host_env  # noqa: E402

RESULTS = {}
binaries = ROOT / "target" / "debug"
with tempfile.TemporaryDirectory(prefix="mmorpg-1837-") as temporary:
    directory = Path(temporary)
    cert, key = directory / "cert.pem", directory / "key.pem"
    subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                    "-keyout", str(key), "-out", str(cert), "-sha256", "-days", "10", "-nodes",
                    "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
                   check=True, capture_output=True, timeout=15)
    key.chmod(0o600)
    pipelines = directory / "pipelines"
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
            runs = (("cold-no-cache", {"MMORPG_PIPELINE_CACHE": "off"}),
                    ("first-launch", {}), ("second-launch", {}),
                    ("cold-no-cache-2", {"MMORPG_PIPELINE_CACHE": "off"}), ("third-launch", {}))
            for name, extra in runs:
                capture = OUT / f"native-{name}"
                client_env = {k: v for k, v in os.environ.items() if not k.startswith("MMORPG_")}
                client_env.update(MMORPG_LOAD_OVERLAY="1", MMORPG_LOAD_CAPTURE=str(capture),
                                  MMORPG_LOAD_CAPTURE_PICKER_FRAMES="600", MMORPG_LOAD_CAPTURE_ENTER="1",
                                  MMORPG_PIPELINE_CACHE_DIR=str(pipelines), __GL_SHADER_DISK_CACHE="0", **extra)
                with (OUT / f"native-{name}.log").open("w") as client_log:
                    started = time.monotonic()
                    code = subprocess.run([*command, "--frames", "3000"], cwd=ROOT, env=client_env,
                                          stdout=client_log, stderr=client_log, timeout=900).returncode
                row = {"exit": code, "seconds": round(time.monotonic() - started, 1),
                       "cacheFiles": sorted((p.name, p.stat().st_size) for p in pipelines.glob("*")) if pipelines.exists() else []}
                for stage in ("picker", "entered"):
                    path = capture / f"native-{stage}.json"
                    if path.exists():
                        nodes = {n["id"]: n for n in json.loads(path.read_text())["nodes"]}
                        warm = nodes.get("pipeline:skinned", {})
                        if warm.get("doneMs") is not None:
                            row["warmUpMs"] = round(warm["doneMs"] - warm["startMs"])
                RESULTS[name] = row
                print(name, json.dumps(row), flush=True)
        finally:
            host.terminate()
            host.wait(timeout=10)
(OUT / "results.json").write_text(json.dumps(RESULTS, indent=1))
