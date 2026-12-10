#!/usr/bin/env python3
"""Build and exercise a native client against a disposable local zone host.

Requires OpenSSL and a working GPU backend (a software Vulkan adapter also works).
--window additionally opens a native window for 120 frames. No external services.
--review-shots DIR instead saves offscreen frames at the fixed poses of scripts/review-poses.json
(the browser review shots', #865) as DIR/<name>.png, without the host smoke.
"""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from harness import ROOT, free_port, host_env


def client_step(root, command, step, timeout):
    """Run one native client step; a timeout names the step and the limit (#1161)."""
    try:
        subprocess.run(command, cwd=root, check=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise TimeoutError(f"{step} did not finish within {timeout:g} s; "
                           "raise --client-timeout on a cold or loaded machine") from None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--review-shots", type=Path, metavar="DIR",
                        help="only save native frames at the review poses into DIR")
    parser.add_argument("--review-poses", type=Path, metavar="FILE",
                        help="poses for --review-shots (default scripts/review-poses.json)")
    # A cold client on a loaded machine took 71-124 s for --smoke (#1161).
    parser.add_argument("--client-timeout", type=float, default=300, metavar="SECONDS",
                        help="limit for each native client run (default 300)")
    args = parser.parse_args()
    root = ROOT
    # The client build lists the asset-tooling bundles (a dev build reads them at run time, #1326); fetching is idempotent.
    subprocess.run([str(root / "scripts" / "fetch-bundles.sh")], cwd=root, check=True, timeout=600)
    if args.review_shots:
        environment = dict(os.environ, MMORPG_REVIEW_SHOTS=str(args.review_shots.resolve()))
        if args.review_poses:
            environment["MMORPG_REVIEW_POSES"] = str(args.review_poses.resolve())
        subprocess.run([
            "cargo", "test", "--release", "--locked", "-p", "mmorpg-client", "--lib",
            "review_pose_shots", "--", "--ignored", "--nocapture",
        ], cwd=root, env=environment, check=True, timeout=1800)
        return
    subprocess.run(["cargo", "build", "--locked", "-p", "mmorpg-client", "-p", "mmorpg-game-server"], cwd=root, check=True, timeout=600)
    # The GPU tests below run under 120 s limits each; compile their binaries first, so the limits bound the runs.
    subprocess.run(["cargo", "test", "--locked", "-p", "mmorpg-client", "--lib", "--test", "client", "--no-run"],
                   cwd=root, check=True, timeout=1800)
    metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"], cwd=root, timeout=30))
    suffix = ".exe" if os.name == "nt" else ""
    binaries = Path(metadata["target_directory"]) / "debug"
    with tempfile.TemporaryDirectory(prefix="mmorpg-native-") as temporary:
        directory = Path(temporary)
        certificate = directory / "cert.pem"
        key = directory / "key.pem"
        subprocess.run([
            "openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
            "-keyout", str(key), "-out", str(certificate), "-sha256", "-days", "10", "-nodes",
            "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
        ], check=True, capture_output=True, timeout=15)
        key.chmod(0o600)
        port = free_port(socket.SOCK_DGRAM)
        status_port = free_port(socket.SOCK_STREAM)
        # Do not inherit an existing recovery directory or custom route/zone set.
        environment = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}
        environment.update(host_env(cert=certificate, key=key, port=port, status_port=status_port, drain_grace_ms=20))
        with (directory / "server.log").open("w+") as log:
            server = subprocess.Popen([str(binaries / f"mmorpg-zone-host{suffix}")], cwd=root, env=environment, stdout=log, stderr=log)
            try:
                # The debug host builds Greyhaven's zone before /readyz answers: 11.8 s on the dev machine (2026-12-10).
                deadline = time.monotonic() + 60
                opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
                while True:
                    if server.poll() is not None:
                        raise RuntimeError("zone host exited before readiness")
                    try:
                        with opener.open(f"http://127.0.0.1:{status_port}/readyz", timeout=0.5) as response:
                            if response.status == 200:
                                break
                    except (urllib.error.URLError, TimeoutError):
                        pass  # A refused/not-ready endpoint is expected during bounded startup.
                    if time.monotonic() >= deadline:
                        raise TimeoutError("zone host never became ready")
                    time.sleep(0.05)
                command = [str(binaries / f"mmorpg-client{suffix}"), "--url", f"https://127.0.0.1:{port}/game/matches/zone-1", "--certificate", str(certificate)]
                client_step(root, [*command, "--smoke"], "native client --smoke", args.client_timeout)
                # The world health-bar pixel check went with the world bars (#1651); its nameplate successor is #1860.
                subprocess.run([
                    "cargo", "test", "--locked", "-p", "mmorpg-client", "--lib",
                    "the_projected_combat_hud_changes_gpu_pixels", "--", "--ignored", "--nocapture",
                ], cwd=root, check=True, timeout=120)
                subprocess.run([
                    "cargo", "test", "--locked", "-p", "mmorpg-client", "--lib",
                    "authored_outpost_relief_approaches_render_on_the_native_gpu", "--", "--ignored", "--nocapture",
                ], cwd=root, check=True, timeout=120)
                subprocess.run([
                    "cargo", "test", "--locked", "-p", "mmorpg-client", "--lib",
                    "the_egui_interface_paints_over_the_native_world", "--", "--ignored", "--nocapture",
                ], cwd=root, check=True, timeout=120)
                # The inn journey (#158) over its own disposable zone host: two clients, one door.
                subprocess.run([
                    "cargo", "test", "--locked", "-p", "mmorpg-client", "--test", "client",
                    "connected_world::the_inn_journey", "--", "--nocapture",
                ], cwd=root, check=True, timeout=300)
                if args.window:
                    client_step(root, [*command, "--frames", "120"], "native client --frames 120", args.client_timeout)
            except BaseException:
                log.flush()
                log.seek(0)
                print(log.read())
                raise
            finally:
                server.terminate()
                try:
                    server.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait(timeout=5)


if __name__ == "__main__":
    main()
