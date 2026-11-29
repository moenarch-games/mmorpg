#!/usr/bin/env python3
# /// script
# dependencies = ["playwright"]
# ///
"""Greyhaven's native frames through render-engine in a browser (WebGPU, #1291).

Builds `mmorpg-webgpu-spike` (the native client's zone, scenery, presentation and renderer for
`wasm32-unknown-unknown`), generates its bindings into the ignored `web/webgpu-spike/pkg`, opens
`web/webgpu-spike/` in Playwright's Chromium on the hardware GPU and prints one JSON report: per
frame-time view (`hub`, `woods`, `vale`, `lake`, `starter`, `crowd`) the main thread's median
and p95 milliseconds for building a frame and for rendering it, the wall time per frame with the
waits for the GPU, the first frame, and render-engine's work counts. One captured frame per view
is written beside the report. Evidence for a decision, not a gate and not a client.

Prerequisites: `scripts/fetch-bundles.sh`, the wasm-bindgen CLI `web/scripts/build-wasm.ts`
installs (`cd web && bun run build:wasm` once), Playwright for Python and a GPU.
Run from the repository root:
    uv run --with playwright scripts/webgpu-spike.py [--out artifacts/webgpu-spike] [--frames 240]
"""
from __future__ import annotations

import argparse
import base64
import functools
import http.server
import json
import re
import subprocess
import threading
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
PAGE = ROOT / "web" / "webgpu-spike"
TARGET = "wasm32-unknown-unknown"
# Chromium's WebGPU on the host's Vulkan driver, as render-engine's browser scripts launch it.
GPU_ARGS = ["--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPU", "--use-vulkan=native",
            "--ignore-gpu-blocklist", "--enable-gpu", "--use-angle=vulkan", "--enable-webgpu-developer-features"]


class Handler(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        # Cross-origin isolation: performance.now() at 5 µs instead of 100 µs.
        self.send_header("Cross-Origin-Opener-Policy", "same-origin")
        self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
        super().end_headers()

    def log_message(self, *_args):
        pass


Handler.extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm", ".js": "text/javascript"}


def build():
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "mmorpg-webgpu-spike", "--target", TARGET], cwd=ROOT, check=True)
    locked = re.search(r'name = "wasm-bindgen"\nversion = "([^"]+)"', (ROOT / "Cargo.lock").read_text()).group(1)
    cli = ROOT / "target" / "tools" / "wasm-bindgen-cli" / locked / "bin" / "wasm-bindgen"
    if not cli.is_file():
        raise SystemExit(f"No wasm-bindgen {locked} CLI at {cli}: run `cd web && bun run build:wasm` once.")
    subprocess.run([str(cli), "--target", "web", "--no-typescript", "--out-dir", str(PAGE / "pkg"),
                    str(ROOT / "target" / TARGET / "release" / "mmorpg_webgpu_spike.wasm")], cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=ROOT / "artifacts" / "webgpu-spike")
    parser.add_argument("--frames", type=int, default=240)
    parser.add_argument("--views", help="comma-separated view names (default: all)")
    parser.add_argument("--no-build", action="store_true", help="use the bindings already in web/webgpu-spike/pkg")
    parser.add_argument("--timeout", type=float, default=900.0, help="seconds to wait for the page")
    args = parser.parse_args()
    if not args.no_build:
        build()
    args.out.mkdir(parents=True, exist_ok=True)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=str(PAGE)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    query = f"?frames={args.frames}" + (f"&views={args.views}" if args.views else "")
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(headless=True, args=GPU_ARGS)
        page = browser.new_page(viewport={"width": 1440, "height": 900})
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.on("console", lambda message: errors.append(message.text) if message.type == "error" else None)
        page.goto(f"http://127.0.0.1:{server.server_port}/{query}")
        page.wait_for_function("globalThis.spike && (globalThis.spike.done || globalThis.spike.error)", timeout=args.timeout * 1000)
        report = page.evaluate("globalThis.spike")
        report["browser"] = browser.version
        report["pageErrors"] = errors
        browser.close()
    server.shutdown()
    for view, shot in report.pop("shots", {}).items():
        (args.out / f"{view}.png").write_bytes(base64.b64decode(shot.split(",", 1)[1]))
    text = json.dumps(report, indent=2)
    (args.out / "report.json").write_text(text + "\n")
    print(text)
    if report.get("error"):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
