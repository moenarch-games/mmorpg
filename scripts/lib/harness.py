"""Shared harness for the smoke, review, profile and load scripts (#1559).

One home for the values those scripts used to copy: the repository root, a free
loopback port, the static server for `web/dist` under `/mmorpg/`, Chromium's
software and GPU flags, the PostgreSQL image and the zone host's environment.
Scripts load it the way they load `native_window`:

    sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
    from harness import ROOT, free_port, serve_dist

Viewport sizes stay with each script: their differences are deliberate.
"""
import functools
import tempfile
import http.server
import socket
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DIST = ROOT / "web" / "dist"

# Chromium's WebGL on SwiftShader: no GPU needed.
SOFTWARE_GL_FLAGS = ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
# Chromium's WebGPU on the host's Vulkan driver, as render-engine's browser scripts launch it:
# without these a headless Chromium has `navigator.gpu` but gives no adapter.
WEBGPU_FLAGS = ["--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU", "--use-vulkan=native"]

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
    server = server_class(("127.0.0.1", port), functools.partial(handler, directory=str(directory)))
    server.url = f"http://127.0.0.1:{server.server_port}/mmorpg/"
    server.thread = threading.Thread(target=server.serve_forever, daemon=True)
    server.thread.start()
    return server


def postgres_port(port):
    """`docker run` arguments publishing a PostgreSQL container's port on loopback `port`."""
    return ["-p", f"127.0.0.1:{port}:5432"]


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
