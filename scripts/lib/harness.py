"""Shared harness for the smoke, review, profile and load scripts (#1559).

One home for what those scripts used to copy: the repository root, a free loopback
port, the static server for `web/dist` under `/mmorpg/`, Chromium's software and GPU
flags, the PostgreSQL image, the zone host's environment, certificate and migration,
and waiting for, starting and stopping disposable processes.
Scripts load it the way they load `native_window`:

    sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
    from harness import ROOT, free_port, serve_dist

Viewport sizes stay with each script: their differences are deliberate.
"""
import functools
import http.server
import json
import os
import socket
import subprocess
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DIST = ROOT / "web" / "dist"

# Chromium's WebGL on SwiftShader: no GPU needed.
SOFTWARE_GL_FLAGS = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
# Chromium's WebGPU on the host's Vulkan driver, as render-engine's browser scripts launch it:
# without these a headless Chromium has `navigator.gpu` but gives no adapter. It has no surface to present to either,
# and asked for one it finds no adapter (Chromium 1260 on the NVIDIA 595 driver).
WEBGPU_FLAGS = ["--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU", "--use-vulkan=native", "--disable-vulkan-surface"]

POSTGRES_IMAGE = "postgres:17"

# The Greyhaven zone a single-zone host serves; `mmorpg-zone-host`'s DEFAULT_ZONE_IDS.
GREYHAVEN_ZONE = "1"
# `mmorpg-zone-host`'s defaults: DEFAULT_PORT, game-server's DEFAULT_HOST_STATUS_PORT, DEFAULT_DRAIN_GRACE_MS.
DEFAULT_PORT = 4433
DEFAULT_STATUS_PORT = 8080
DEFAULT_DRAIN_GRACE_MS = 500


def GPU_FLAGS(webgpu=False, angle="vulkan"):
    """Chromium on the host GPU through ANGLE `angle`; `webgpu` adds Chromium's WebGPU on Vulkan."""
    flags = ["--enable-gpu", f"--use-angle={angle}", "--ignore-gpu-blocklist"]
    return flags + WEBGPU_FLAGS if webgpu else flags


def free_port(kind=socket.SOCK_STREAM):
    """An OS-selected loopback port for a disposable process (TEST-016); SOCK_DGRAM for QUIC."""
    with socket.socket(socket.AF_INET, kind) as reservation:
        reservation.bind(("127.0.0.1", 0))
        return reservation.getsockname()[1]


class DistHandler(http.server.SimpleHTTPRequestHandler):
    """Serves the built bundle under `/mmorpg/`, the GitHub Pages base path, without request logs."""

    def do_GET(self):
        if self.path.startswith("/mmorpg/"):
            self.path = self.path[len("/mmorpg"):]
        super().do_GET()

    def log_message(self, *_args):
        pass


def serve_dist(directory=DIST, handler=DistHandler, server_class=http.server.ThreadingHTTPServer, port=0):
    """Serves `directory` on loopback from a daemon thread. The server carries `thread` and `url`
    (the `/mmorpg/` page); stop it with `shutdown()` and `server_close()`."""
    if not (Path(directory) / "index.html").is_file():
        raise RuntimeError("Build the production web bundle first (cd web && bun run build).")
    server = server_class(("127.0.0.1", port), functools.partial(handler, directory=str(directory)))
    server.url = f"http://127.0.0.1:{server.server_port}/mmorpg/"
    server.thread = threading.Thread(target=server.serve_forever, daemon=True)
    server.thread.start()
    return server


def frames(page, count=3):
    """Waits `count` animation frames of `page`."""
    page.evaluate("""count => new Promise(resolve => {
      function next() { if (--count <= 0) resolve(); else requestAnimationFrame(next); }
      requestAnimationFrame(next);
    })""", count)


def percentile(values, p, digits=3):
    """The nearest-rank `p`th percentile, or None of nothing."""
    if not values:
        return None
    return round(sorted(values)[round(p / 100 * (len(values) - 1))], digits)


def debug_directory(checkout=ROOT):
    """Where Cargo puts the debug binaries of the workspace at `checkout`."""
    metadata = subprocess.check_output(["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"],
                                       cwd=checkout, timeout=60)
    return Path(json.loads(metadata)["target_directory"]) / "debug"


def localhost_certificate(directory):
    """A throwaway certificate for localhost and its key; WebTransport certificate hashes allow at most 14 days."""
    certificate, key = Path(directory) / "cert.pem", Path(directory) / "key.pem"
    subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                    "-keyout", str(key), "-out", str(certificate), "-sha256", "-days", "10", "-nodes",
                    "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1"],
                   check=True, capture_output=True, timeout=60)
    key.chmod(0o600)
    return certificate, key


def wait_for(predicate, timeout, description, interval=0.1):
    """The first true value of `predicate`, asked until `timeout` seconds have passed."""
    deadline = time.monotonic() + timeout
    while not (value := predicate()):
        if time.monotonic() >= deadline:
            raise TimeoutError(f"timed out waiting for {description}")
        time.sleep(interval)
    return value


def wait_ready(process, status_port, name, timeout=60):
    """Waits until the host `process` answers `/readyz`; a debug host first builds Greyhaven's zone, 11.8 s on the dev
    machine (2026-12-10)."""
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def ready():
        if process.poll() is not None:
            raise RuntimeError(f"{name} exited before readiness")
        try:
            with opener.open(f"http://127.0.0.1:{status_port}/readyz", timeout=0.5) as response:
                return response.status == 200
        except OSError:
            return False  # Not ready yet during bounded startup.

    wait_for(ready, timeout, f"{name} to become ready", interval=0.05)


def stop_process(process, timeout=10):
    """Terminates `process`, and kills it after `timeout` seconds."""
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def start_process(stack, directory, name, arguments, environment):
    """Starts a process in `directory` that logs to `<name>.log` there and stops with the ExitStack `stack`."""
    log = stack.enter_context((directory / f"{name}.log").open("w"))
    process = subprocess.Popen(arguments, cwd=directory, env=environment, stdout=log, stderr=subprocess.STDOUT)
    stack.callback(stop_process, process)
    return process


def postgres_port(port):
    """`docker run` arguments publishing a PostgreSQL container's port on loopback `port`."""
    return ["-p", f"127.0.0.1:{port}:5432"]


def wait_postgres(container):
    """Waits until the PostgreSQL in the Docker `container` accepts connections."""
    wait_for(lambda: subprocess.run(["docker", "exec", container, "pg_isready", "-U", "postgres", "-h", "127.0.0.1"],
                                    capture_output=True, timeout=10).returncode == 0, 60, "PostgreSQL")


def migrate(host, url):
    """The explicit migration step, before any host serves: `mmorpg-zone-host` applies the schemas to `url`."""
    environment = {key: value for key, value in os.environ.items() if not key.startswith("MMORPG_")}
    environment.update(MMORPG_PERSISTENCE_MODE="migrate", MMORPG_MIGRATION_DATABASE_URL=url)
    result = subprocess.run([str(host)], env=environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, timeout=300)
    if result.returncode != 0:
        raise RuntimeError(f"migration failed: {result.stdout[-2000:]}")


@functools.cache
def wal_dir():
    """This script run's local write-ahead log directory for its durable hosts (ADR 0023)."""
    return tempfile.mkdtemp(prefix="mmorpg-wal-")


def host_env(*, cert, key, zones=GREYHAVEN_ZONE, port=DEFAULT_PORT, status_port=DEFAULT_STATUS_PORT,
             drain_grace_ms=DEFAULT_DRAIN_GRACE_MS, **extra):
    """`mmorpg-zone-host`'s serving environment: zones (one ID or several), QUIC and status ports,
    TLS files and drain grace, defaulting to the host's own defaults, plus any other `MMORPG_*` settings.
    A durable host's default crash-loss policy, `selective`, keeps a local write-ahead log (ADR 0023):
    `MMORPG_WAL_DIR` defaults to one directory per script run, so a restarted host finds its log."""
    if not isinstance(zones, (str, int)):
        zones = ",".join(str(zone) for zone in zones)
    environment = {
        "MMORPG_ZONE_IDS": str(zones), "MMORPG_PORT": str(port), "MMORPG_STATUS_PORT": str(status_port),
        "MMORPG_CERT_PEM": str(cert), "MMORPG_KEY_PEM": str(key), "MMORPG_DRAIN_GRACE_MS": str(drain_grace_ms),
        "MMORPG_WAL_DIR": wal_dir(),
    }
    environment.update({name: str(value) for name, value in extra.items()})
    return environment
