#!/usr/bin/env python3
"""Greyhaven gameplay frame-time and keyboard-latency profile in Chromium (#546).

Drives the production bundle (`web/dist`, `?debug&profile`) through four scenarios and prints
one JSON report:

- `selection-keys`: character-selection keyboard input (turntable arrows, Tab, Enter → Enter World);
- `idle`: the Greyhaven view after entry, nobody touching anything;
- `move-rotate`: W held while the mouse drags the camera, plus repeated W taps from standstill
  for keyboard → first drawn movement;
- `dense-woods` / `dense-hub` / `western-lake` / `overview`: woodland vegetation, the hub,
  Stillwater's shore and the whole Vale, through the existing debug viewpoints.

`--activity battle-royale` profiles the Battle Royale practice arena (#552) instead: `idle`,
`move-rotate` and `key-to-motion` in the fortress courtyard, and `overview` over the whole fortress.

Sources, all opt-in and read-only:
- the page's `?profile` frame phases (`web/src/world/frame-profile.ts`): main-thread CPU per phase;
- Event Timing (`event` entries: input delay, handler time, duration to next paint, i.e. INP) and
  Long Animation Frames, from a `PerformanceObserver` this script installs;
- WebGL draw calls and triangles from wrapped draw entry points (including the `WEBGL_multi_draw`
  entry points `BatchedMesh` uses, each counting its `drawcount` draws), and three's own counts per render
  pass (sun cascades, local shadows, main, post) with the main pass's top contributors;
- GPU execution time per render pass (#1106) from the page's `EXT_disjoint_timer_query_webgl2` queries, only when
  the browser exposes it (reported as unsupported otherwise): `gpuByPass` (sky, sun cascades, local shadows, main
  opaque, sky composite, main transparent, tone mapping, output, and the time between passes) and `gpuByLabel`
  (the main passes split by what draws: grass, terrain, static scene, water, units, nature (its masked leaves and their
  depth pass apart, #1114), ground detail, kits, other, and
  their MSAA resolves), p50/p95 per frame; `gpuMs` is their sum per frame. A timer query also counts the time the GPU waits for the main thread to issue the commands it spans,
  so each pass carries `issueP50`, the main-thread time it was open: GPU time near it marks a pass bound by issuing,
  not by the GPU;
- `--fill-test`: idle, move-rotate, dense-woods and dense-hub again at pixel ratio 0.5, compared per pass with
  pixel ratio 1 (`fillTest.comparison`): a pass falling towards a quarter is fill-bound, one that holds is
  vertex- or draw-bound;
- a Chromium trace of `move-rotate` (`--trace`): busy time of the renderer main, GPU and
  compositor threads, GC, and the longest renderer tasks;
- JS↔WASM boundary crossings per frame (#1256, `wasmBoundaryPerFrame`): calls into the module's exports,
  its calls into JS imports, and the bytes the bindings copied in and out, with the most called exports
  (`wasmBoundary`);
- memory after the scenarios (#1381, `memory`): V8 heap, three's live geometries, textures and programs, and the
  startup marks;
- `--combat` (#1381): the `arcanist-pack` review scenario, the wolf pack pulled and cast at, as `combat`;
  `--size WxH` runs the main scenarios at another viewport (hardware tier benchmarks, docs/reviews/hardware-tiers/).
- `--renderer webgl2|webgpu` (#1469): profile the same routes with either renderer, with the CPU time
  inside animation callbacks measured on both. WebGPU reports sampled render-engine CPU time and draws.
- `--entry immediate|warmed` measures startup alone, on the first visit and a reload in the same context.
- `--creator` (#855) measures the character creator journey alone while the world prepares behind it: frame pacing,
  missed refresh intervals, long tasks and input to visible change per phase (`--creator-cpu` adds a V8 profile per
  phase, `--trace` a Chromium trace).

Runtime budgets (#1256): `--budgets .performance/runtime.json --baseline .performance/browser-baseline.json`
checks the `browser` section's scenarios. A ceiling crossed exits non-zero after the report; a metric worse
than the baseline by the section's ratio prints a warning. `--write-baseline` records the measured values.
Hosted CI runners have no GPU, so this runs on a GPU machine:
    uv run --with playwright python scripts/profile-browser.py --no-sweep \
        --budgets .performance/runtime.json --baseline .performance/browser-baseline.json

`requestAnimationFrame` intervals are frame pacing, not GPU time; they are reported as such.

Prerequisites: build web/ (bun run build) and Playwright for Python (see smoke-browser.py).
Run from the repository root:
    python scripts/profile-browser.py --out artifacts/profile/report.json --trace artifacts/profile
Defaults: Playwright's full Chromium in new headless mode (`--channel chromium`) on the hardware GPU
(ANGLE on Vulkan; `--angle gl` for ANGLE OpenGL, which needs a display, or `--angle gl-egl` without one), 1440x900 at pixel ratio 1, then a
viewport/pixel-ratio sweep of `idle` and `overview`. A software renderer (SwiftShader, llvmpipe) stops the run.
Not the default headless shell: while the page holds Pointer Lock (mouse-look), the shell stalls
WebGL for 100 to 500 ms every few frames, which headed and new-headless Chrome never do (#727).
"""
from __future__ import annotations

import argparse
import json
import math
import os
import re
import statistics
import sys
import threading
import time
from pathlib import Path

from playwright.sync_api import TimeoutError as PlaywrightTimeout, expect, sync_playwright

import runtime_budget

sys.path.insert(0, str(Path(__file__).resolve().parent / "lib"))
from harness import DIST, GPU_FLAGS, DistHandler, serve_dist

# The `--angle` backends, with the flags each adds to harness.GPU_FLAGS when WebGPU is off.
ANGLE_ARGS = {
    # Reaches the host GPU headless, as in review-shots.py, but composites in software: every frame is read back with a
    # synchronous ReadPixels on the page's main thread, so rAF pacing is not a GPU-composited browser's (#1113).
    "vulkan": ["--enable-features=Vulkan"],
    # Hardware compositing, as desktop Chromium on Linux. Needs a display (headless is fine while one is there);
    # without one it falls back to SwiftShader, which stops the run.
    "gl": [],
    # OpenGL ES through EGL: reaches the GPU headless without a display (or while its screen is locked, when `gl` gets no
    # WebGL context), as `gl` does with one (#1113).
    "gl-egl": [],
}
# Renderer strings of software rasterizers: their frame times say nothing about the game on a GPU.
SOFTWARE_RENDERERS = re.compile(r"swiftshader|llvmpipe|softpipe|software", re.IGNORECASE)
SWEEP = [(1280, 720, 1), (1920, 1080, 1), (1920, 1080, 2), (2560, 1440, 2)]
TRACE_CATEGORIES = [
    "toplevel", "devtools.timeline", "disabled-by-default-devtools.timeline", "blink.user_timing",
    "v8", "v8.execute", "gpu", "viz", "cc", "benchmark", "loading",
]
ART_DIRECTORIES = {"authored", "buildings", "characters", "effects", "scenery", "sounds"}
GRAPHICS = "window.__valeDebug.graphics()"

INIT_SCRIPT = r"""(() => {
  const probe = window.__probe = {
    keys: [], events: [], loaf: [], draws: 0, triangles: 0,
  };
  addEventListener("keydown", (event) => probe.keys.push({ code: event.code, t: event.timeStamp, repeat: event.repeat }), true);
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        probe.events.push({ name: e.name, start: e.startTime, processingStart: e.processingStart,
          processingEnd: e.processingEnd, duration: e.duration, interactionId: e.interactionId ?? 0 });
      }
    }).observe({ type: "event", durationThreshold: 16, buffered: true });
  } catch {}
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        probe.loaf.push({ start: e.startTime, duration: e.duration, blocking: e.blockingDuration,
          render: e.renderStart ? e.startTime + e.duration - e.renderStart : 0,
          scripts: [...(e.scripts ?? [])].sort((a, b) => b.duration - a.duration).slice(0, 3).map((s) => ({ invoker: s.invoker,
            duration: Math.round(s.duration), source: `${s.sourceFunctionName || "?"} ${(s.sourceURL || "").split("/").pop()}:${s.sourceCharPosition}` })) });
      }
    }).observe({ type: "long-animation-frame", buffered: true });
  } catch {}
  const profile = new URLSearchParams(location.search).has("profile");
  for (const Type of profile ? [window.WebGLRenderingContext, window.WebGL2RenderingContext] : []) {
    if (!Type) continue;
    const count = (mode, n, instances) => { probe.draws++; if (mode === 4) probe.triangles += (n / 3) * (instances ?? 1); };
    const wrap = (name, fn) => { const original = Type.prototype[name]; if (original) Type.prototype[name] = function (...a) { fn(a); return original.apply(this, a); }; };
    wrap("drawArrays", (a) => count(a[0], a[2]));
    wrap("drawElements", (a) => count(a[0], a[1]));
    wrap("drawArraysInstanced", (a) => count(a[0], a[2], a[3]));
    wrap("drawElementsInstanced", (a) => count(a[0], a[1], a[4]));
    // BatchedMesh draws through WEBGL_multi_draw: one call, `drawcount` draws, each with its
    // own count (and instance count). Arguments: [mode, counts, countsOffset, instances,
    // instancesOffset, drawcount] positions per entry point.
    const multi = (a, c, co, i, io, n) => {
      const drawcount = a[n];
      probe.draws += drawcount;
      if (a[0] !== 4) return;
      for (let k = 0; k < drawcount; k++) probe.triangles += (a[c][a[co] + k] / 3) * (i === null ? 1 : a[i][a[io] + k]);
    };
    const multiDraw = {
      multiDrawArraysWEBGL: (a) => multi(a, 3, 4, null, null, 5),
      multiDrawElementsWEBGL: (a) => multi(a, 1, 2, null, null, 6),
      multiDrawArraysInstancedWEBGL: (a) => multi(a, 3, 4, 5, 6, 7),
      multiDrawElementsInstancedWEBGL: (a) => multi(a, 1, 2, 6, 7, 8),
      multiDrawArraysInstancedBaseInstanceWEBGL: (a) => multi(a, 3, 4, 5, 6, 9),
      multiDrawElementsInstancedBaseVertexBaseInstanceWEBGL: (a) => multi(a, 1, 2, 6, 7, 12),
    };
    const wrapped = new WeakSet();
    const getExtension = Type.prototype.getExtension;
    Type.prototype.getExtension = function (...args) {
      const extension = getExtension.apply(this, args);
      const proto = extension && Object.getPrototypeOf(extension);
      if (proto && !wrapped.has(proto)) {
        wrapped.add(proto);
        for (const [name, fn] of Object.entries(multiDraw)) {
          const original = proto[name];
          if (original) proto[name] = function (...a) { fn(a); return original.apply(this, a); };
        }
      }
      return extension;
    };
  }
  // GPU time comes from the page's own per-pass timer queries (`frame-profile.ts`, #1106): timer queries cannot
  // nest, so the probe times no whole frame around them.
  probe.take = () => {
    const out = { keys: probe.keys.splice(0), events: probe.events.splice(0), loaf: probe.loaf.splice(0),
      draws: probe.draws, triangles: probe.triangles };
    probe.draws = 0; probe.triangles = 0;
    return out;
  };
})();"""

RAF_PROBE = r"""(() => {
  const schedule = window.requestAnimationFrame.bind(window);
  let frames = [], current, snapshots = [], sampledAt = -Infinity;
  const webgpu = new URLSearchParams(location.search).get("renderer") === "webgpu";
  window.requestAnimationFrame = (callback) => schedule((raf) => {
    if (current?.raf !== raf) {
      current = { raf, cpu: 0 };
      frames.push(current);
    }
    const start = performance.now();
    try { callback(raf); }
    finally { current.cpu += performance.now() - start; }
    if (webgpu && raf - sampledAt >= 125) {
      sampledAt = raf;
      const graphics = window.__valeDebug?.graphics();
      if (graphics?.worldState === "drawing" && graphics.gpu) snapshots.push({ raf, ...graphics.gpu });
    }
  });
  window.__probe.takeRaf = () => {
    const capture = { frames: frames.slice(0, -1), webgpu, gpu: snapshots };
    frames = current ? [current] : [];
    snapshots = [];
    return capture;
  };
})();"""

LONG_TASK_PROBE = r"""(() => {
  const tasks = window.__longTasks = [];
  new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) tasks.push([entry.startTime, entry.duration]);
  }).observe({ type: "longtask", buffered: true });
})();"""


class Handler(DistHandler):
    def copyfile(self, source, outputfile):
        super().copyfile(source, outputfile)
        # Count completed HTTP bodies, including service-worker requests that reach the server.
        # Cached hits and 304 responses never get here.
        if hasattr(self.server, "transfer"):
            directory = self.path.lstrip("/").split("/", 1)[0]
            with self.server.transfer_lock:
                self.server.transfer["art" if directory in ART_DIRECTORIES else "other"] += source.tell()


def webgl_renderer(browser):
    """The WebGL 2 renderer string of a blank page in `browser`."""
    page = browser.new_page()
    try:
        return page.evaluate("""() => { const gl = document.createElement('canvas').getContext('webgl2');
          const d = gl && gl.getExtension('WEBGL_debug_renderer_info');
          return d ? gl.getParameter(d.UNMASKED_RENDERER_WEBGL) : null; }""")
    finally:
        page.close()


def pct(values, p):
    if not values:
        return None
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, round(p / 100 * (len(ordered) - 1))))
    return round(ordered[index], 2)


def dist(values):
    return {"n": len(values), "p50": pct(values, 50), "p95": pct(values, 95), "p99": pct(values, 99),
            "max": round(max(values), 2) if values else None, "mean": round(statistics.fmean(values), 2) if values else None}


# `--quality` (#1383): the graphics preset the page draws, through its `?quality=` suggestion override; empty draws
# the device's own suggestion.
QUALITY_QUERY = ""


class Session:
    def __init__(self, browser, url, width, height, scale, activity=None, scenario=None, *, renderer=None, entry=False):
        self.width, self.height, self.scale = width, height, scale
        self.activity = activity
        self.backend = renderer
        self.entry = entry
        self.context = browser.new_context(viewport={"width": width, "height": height}, device_scale_factor=scale)
        # Install both together. Playwright does not order separate init scripts.
        extra_probe = LONG_TASK_PROBE if entry else RAF_PROBE if renderer else ""
        self.context.add_init_script(INIT_SCRIPT + extra_probe)
        self.page = self.context.new_page()
        self.errors = []
        self.page.on("pageerror", lambda error: self.errors.append(str(error)))
        # Bytes served per Outpost kit bundle file (the local server sends Content-Length).
        self.outpost_files = {}
        self.page.on("response", lambda response: "/buildings/outpost.kit/" in response.url and self.outpost_files.__setitem__(
            response.url, int(response.headers.get("content-length", "0"))))
        self.url = url + "?debug" + ("" if entry else "&profile") + QUALITY_QUERY
        if renderer:
            self.url += f"&renderer={renderer}"
        if scenario:
            # A review scenario (#371) skips selection and enters its world directly.
            self.url += f"&scenario={scenario}&seed=1"
            started = time.monotonic()
            self.page.goto(self.url)
            expect(self.page.locator(".hud").first).to_be_visible(timeout=120_000)
            self.cold_selection_s = round(time.monotonic() - started, 2)
        else:
            if activity:
                self.url += f"&activity={activity}"
            self.cold_selection_s = self.navigate()

    def navigate(self, *, reload=False):
        started = time.monotonic()
        ready = "domcontentloaded" if self.entry else "load"
        if reload:
            self.page.reload(wait_until=ready)
        else:
            self.page.goto(self.url, wait_until=ready)
        expect(self.enter_button()).to_be_enabled(timeout=120_000)
        return round(time.monotonic() - started, 2)

    def enter_button(self):
        # The Battle Royale practice arena (#550, #552) enters through its own button.
        name = "^Start practice" if self.activity == "battle-royale" else "^Enter World"
        return self.page.get_by_role("button", name=re.compile(name))

    def frames(self, count):
        self.page.evaluate("""count => new Promise(resolve => {
          function next() { if (--count <= 0) resolve(); else requestAnimationFrame(next); }
          requestAnimationFrame(next);
        })""", count)

    def take(self):
        return self.page.evaluate("""() => ({
          frames: window.__valeProfile.take(), ...window.__probe.take(),
          gpuSupported: window.__valeProfile.gpuSupported(), rafProbe: window.__probe.takeRaf?.()
        })""")

    def renderer(self):
        if self.backend == "webgpu":
            return self.page.evaluate("""async () => {
              const canvas = document.querySelector("canvas.world-gpu");
              const adapter = await navigator.gpu.requestAdapter();
              const { vendor, architecture, description, device } = adapter.info;
              return { renderer: { vendor, architecture, description, device },
                drawingBuffer: [canvas.width, canvas.height], devicePixelRatio };
            }""")
        return self.page.evaluate("""() => { const gl = document.querySelector('#world').getContext('webgl2');
          const d = gl.getExtension('WEBGL_debug_renderer_info');
          return { renderer: d ? gl.getParameter(d.UNMASKED_RENDERER_WEBGL) : null,
            drawingBuffer: [gl.drawingBufferWidth, gl.drawingBufferHeight], devicePixelRatio };
        }""")

    def enter_world(self):
        self.page.locator("#world").focus()
        self.enter_button().focus()
        self.page.keyboard.press("Enter")
        expect(self.page.locator("#character-select")).to_be_hidden(timeout=120_000)
        expect(self.page.locator(".hud")).to_be_visible()
        if self.backend == "webgpu":
            self.page.wait_for_function(f"{GRAPHICS}.worldState === 'drawing'", timeout=120_000)
        if self.activity == "battle-royale":
            # The fortress kit (#591) is the arena's art; profile it, not the graybox it replaces.
            # A bundle that cannot load leaves the graybox, which is profiled instead.
            try:
                self.page.wait_for_function("() => window.__valeDebug.fortress()?.loaded", timeout=60_000)
            except PlaywrightTimeout:
                print("The fortress kit did not load; profiling the graybox", file=sys.stderr)
        self.page.locator("#world").focus()

    def warm(self, seconds=3.0):
        self.page.wait_for_timeout(seconds * 1000)
        self.take()

    def record(self, seconds):
        self.take()
        self.page.wait_for_timeout(seconds * 1000)
        return self.take()

    def close(self):
        self.context.close()


def draws_by_pass(frames):
    """Mean draw calls and triangles per frame of each render pass (`frame-profile.ts`), in draw order."""
    totals = {}
    for f in frames:
        for p in f.get("passes", []):
            entry = totals.setdefault(p["pass"], [0, 0])
            entry[0] += p["calls"]
            entry[1] += p["triangles"]
    n = max(len(frames), 1)
    return {name: {"calls": round(calls / n, 1), "triangles": round(triangles / n)} for name, (calls, triangles) in totals.items()}


def top_contributors(frames, field, top=15):
    """A pass group's largest contributors by mean draw calls per frame: mesh name (digits folded) [| material]."""
    totals = {}
    for f in frames:
        for c in f.get(field, []):
            entry = totals.setdefault(c["key"], [0, 0])
            entry[0] += c["calls"]
            entry[1] += c["triangles"]
    n = max(len(frames), 1)
    ranked = sorted(totals.items(), key=lambda item: -item[1][0])
    return {"distinct": len(ranked),
            "top": [{"key": key, "calls": round(calls / n, 1), "triangles": round(triangles / n)} for key, (calls, triangles) in ranked[:top]]}


def kit_draws(frames, prefix="Outpost kit"):
    """Mean draw calls per frame of the meshes named `prefix…` (a kit's batches), in the main and shadow passes."""
    n = max(len(frames), 1)
    return {group: round(sum(c["calls"] for f in frames for c in f.get(field, []) if c["key"].startswith(prefix)) / n, 1)
            for group, field in (("main", "mainDraws"), ("shadow", "shadowDraws"))}


def gpu_passes(timed, coarse):
    """GPU milliseconds per frame of each pass label, in draw order; a frame that skipped the pass (a kept sun
    cascade) counts 0. `coarse` folds the main passes' draw kinds (`main-opaque:grass`) into their pass. `issueP50`
    is the main thread's time while the label was timed: GPU time near it means the GPU waited for commands."""
    order, per_frame, issued = [], [], []
    for f in timed:
        spent, issue = {}, {}
        for label, ms in f["gpu"].items():
            key = label.split(":")[0] if coarse else label
            if key not in order:
                order.append(key)
            spent[key] = spent.get(key, 0) + ms
            issue[key] = issue.get(key, 0) + (f.get("gpuIssue") or {}).get(label, 0)
        per_frame.append(spent)
        issued.append(issue)
    out = {}
    for key in order:
        values = [spent.get(key, 0) for spent in per_frame]
        drawn = sum(1 for spent in per_frame if key in spent)
        out[key] = {"p50": pct(values, 50), "p95": pct(values, 95), "mean": round(statistics.fmean(values), 3),
                    "issueP50": pct([issue.get(key, 0) for issue in issued], 50), "drawnFraction": round(drawn / len(per_frame), 2)}
    return out


def gpu_summary(frames, supported):
    """The lighting's GPU time per frame (#1106): the whole frame and each render pass, from the page's timer queries."""
    if not supported:
        return {"gpuMs": "unsupported", "gpuByPass": None, "gpuByLabel": None}
    timed = [f for f in frames if isinstance(f.get("gpu"), dict)]
    return {
        "gpuMs": dist([sum(f["gpu"].values()) for f in timed]),
        "gpuIssueMs": dist([sum((f.get("gpuIssue") or {}).values()) for f in timed]),
        "gpuFrames": {"timed": len(timed), "disjoint": sum(1 for f in frames if f.get("gpu") == "disjoint"),
                      "queriesPerFrame": pct([f["gpuSpans"] for f in timed], 50)},
        "gpuByPass": gpu_passes(timed, True),
        "gpuByLabel": gpu_passes(timed, False),
    }


def summarize(sample, seconds):
    probe = sample.get("rafProbe") or {}
    callback_frames = probe.get("frames", [])
    callbacks = {"rafCallbackCpuMs": dist([f["cpu"] for f in callback_frames])} if callback_frames else {}
    if probe.get("webgpu"):
        gpu = probe["gpu"]
        if len(gpu) < 2:
            raise RuntimeError("WebGPU did not supply two frame counter samples")
        span = (gpu[-1]["raf"] - gpu[0]["raf"]) / 1000
        return {
            "seconds": seconds,
            "observedSpanSeconds": round(span, 3),
            "drawnFrames": gpu[-1]["frames"] - gpu[0]["frames"],
            "fps": round((gpu[-1]["frames"] - gpu[0]["frames"]) / span, 1) if span else None,
            "rafIntervalMs": dist([b["raf"] - a["raf"] for a, b in zip(callback_frames, callback_frames[1:])]),
            **callbacks,
            "rendererCpuMs": dist([f["buildMs"] + f["renderMs"] for f in gpu]),
            "gpuMs": "unsupported",
            "drawCallsPerFrame": pct([f["draws"] + f["shadowDraws"] for f in gpu], 50),
            "trianglesPerFrame": pct([f["triangles"] + f["shadowTriangles"] for f in gpu], 50),
            "pendingArt": gpu[-1]["pendingArt"],
            "frameErrors": gpu[-1]["frameErrors"],
            "gpuErrors": gpu[-1]["gpuErrors"],
            "longAnimationFrames": {
                "count": len(sample["loaf"]),
                "worst": sorted(sample["loaf"], key=lambda e: -e["duration"])[:3],
            },
        }
    frames = sample["frames"]
    raf = [b["raf"] - a["raf"] for a, b in zip(frames, frames[1:])]
    cpu = [f["end"] - f["start"] for f in frames]
    phases = {name: dist([f["phases"][name] for f in frames]) for name in (frames[0]["phases"] if frames else {})}
    worst = max(frames, key=lambda f: f["end"] - f["start"]) if frames else None
    span = (frames[-1]["raf"] - frames[0]["raf"]) / 1000 if len(frames) > 1 else 0
    return {
        "seconds": seconds,
        "observedSpanSeconds": round(span, 3),
        "drawnFrames": len(raf),
        # Frames over their own requestAnimationFrame span (#1381, #1422), not over the requested seconds: the
        # recording runs longer when the page's main thread delays the probe's evaluate, which overstated the rate.
        "fps": round((len(frames) - 1) / span, 1) if span > 0 else None,
        "rafIntervalMs": dist(raf),
        "cpuFrameMs": dist(cpu),
        **callbacks,
        "phasesMs": {name: {"p50": d["p50"], "p95": d["p95"], "p99": d["p99"], "max": d["max"]} for name, d in phases.items()},
        "worstCpuFrame": {"ms": round(worst["end"] - worst["start"], 2), "phases": {k: round(v, 2) for k, v in worst["phases"].items()}} if worst else None,
        # The five slowest frames with what the renderer created in them: churn marks a resource stall.
        "worstCpuFrames": [{"ms": round(f["end"] - f["start"], 1), "render": round(f["phases"]["render"], 1),
                            "simulation": round(f["phases"]["simulation"], 1), "ticks": f["ticks"], "created": f["created"]}
                           for f in sorted(frames, key=lambda f: f["start"] - f["end"])[:5]],
        # JS↔WASM boundary crossings per frame (#1256): export calls, the module's calls into JS imports (JS values
        # built or read for Rust) and the bytes the bindings copied in and out. Absent before the page counted them.
        "wasmBoundaryPerFrame": {key: dist([f["wasm"][key] for f in frames if "wasm" in f])
                                 for key in ("calls", "imports", "bytesIn", "bytesOut")},
        "framesCreatingResources": sum(1 for f in frames if f["created"]["geometries"] or f["created"]["materials"] or f["created"]["objects"]),
        "ticksPerFrame": dist([f["ticks"] for f in frames]),
        "nodes": pct([f["nodes"] for f in frames], 50),
        "instanceBatches": pct([f["instanceBatches"] for f in frames], 50),
        "drawCallsPerFrame": round(sample["draws"] / max(len(frames), 1), 1),
        "trianglesPerFrame": round(sample["triangles"] / max(len(frames), 1)),
        # three's own counts per render pass and, for the main and shadow passes, per contributor (mean per frame).
        "drawsByPass": draws_by_pass(frames),
        "outpostKitDraws": kit_draws(frames),
        "mainPassTopContributors": top_contributors(frames, "mainDraws"),
        "shadowPassTopContributors": top_contributors(frames, "shadowDraws"),
        **gpu_summary(frames, sample["gpuSupported"]),
        "longAnimationFrames": {
            "count": len(sample["loaf"]),
            "worst": sorted(sample["loaf"], key=lambda e: -e["duration"])[:3],
        },
        # Event Timing reports only events of 16 ms or more; faster ones are absent, not zero.
        "interactionsOver16Ms": dist([e["duration"] for e in sample["events"] if e["interactionId"]]),
        "slowEvents": sorted(({k: round(v, 1) if isinstance(v, float) else v for k, v in e.items()} for e in sample["events"]), key=lambda e: -e["duration"])[:5],
    }


def interactions(events):
    """Event Timing per interaction: input delay, handler time and duration to the next paint (INP)."""
    out = []
    for e in events:
        if e["interactionId"] == 0 and e["name"] not in ("keydown", "keyup"):
            continue
        out.append({"name": e["name"], "inputDelay": round(e["processingStart"] - e["start"], 1),
                    "handler": round(e["processingEnd"] - e["processingStart"], 1), "duration": round(e["duration"], 1)})
    return out


def selection_keys(session):
    """Character-selection keyboard: turntable arrows, Tab through controls, then Enter on Enter World."""
    page = session.page
    session.take()
    slider = page.get_by_role("slider", name="Character rotation")
    slider.focus()
    for key in ["ArrowRight"] * 10 + ["ArrowLeft"] * 10:
        page.keyboard.press(key)
        page.wait_for_timeout(120)
    for _ in range(6):
        page.keyboard.press("Tab")
        page.wait_for_timeout(120)
    arrows = session.take()
    entered = time.monotonic()

    def enter():
        session.enter_world()
        session.frames(10)
    profile = cpu_profile(session, enter)
    entry_s = round(time.monotonic() - entered, 2)
    entry = session.take()
    entry_events = interactions(entry["events"])
    return {
        "arrowsAndTab": {"interactions": len(interactions(arrows["events"])),
                         "durationMs": dist([e["duration"] for e in interactions(arrows["events"]) if e["name"] == "keydown"]),
                         "worst": sorted(interactions(arrows["events"]), key=lambda e: -e["duration"])[:3]},
        "enterWorldKey": {"wallSeconds": entry_s, "events": sorted(entry_events, key=lambda e: -e["duration"])[:3],
                          "longAnimationFrames": sorted(entry["loaf"], key=lambda e: -e["duration"])[:3],
                          "cpuProfile": profile},
    }


def key_to_motion(session, taps=12):
    """W taps from standstill: keydown timestamp → end of the first frame whose drawn viewer moved."""
    page = session.page
    results = []
    for _ in range(taps):
        session.frames(30)
        session.take()
        page.keyboard.down("KeyW")
        session.frames(20)
        page.keyboard.up("KeyW")
        sample = session.take()
        keys = [k for k in sample["keys"] if k["code"] == "KeyW" and not k["repeat"]]
        frames = sample["frames"]
        if not keys or not frames:
            continue
        t = keys[0]["t"]
        before = [f for f in frames if f["raf"] < t]
        after = [f for f in frames if f["start"] >= t]
        if not before or not after:
            continue
        origin = before[-1]["viewer"]
        moved = next((f for f in after if abs(f["viewer"][0] - origin[0]) + abs(f["viewer"][1] - origin[1]) > 1e-4), None)
        event = next((e for e in sample["events"] if e["name"] == "keydown"), None)
        if moved is None:
            continue
        index = frames.index(moved)
        following = frames[index + 1] if index + 1 < len(frames) else None
        results.append({
            "toFirstMovedFrameEndMs": round(moved["end"] - t, 1),
            "framesUntilMoved": after.index(moved) + 1,
            "ticksBeforeMoved": sum(f["ticks"] for f in after[: after.index(moved) + 1]),
            # The moved frame is presented no earlier than the next frame's begin; an estimate, not an observed present.
            "toNextFrameBeginMs": round(following["raf"] - t, 1) if following else None,
            "eventTimingDurationMs": round(event["duration"], 1) if event else None,
        })
    return {"taps": len(results), "toFirstMovedFrameEndMs": dist([r["toFirstMovedFrameEndMs"] for r in results]),
            "toNextFrameBeginMs": dist([r["toNextFrameBeginMs"] for r in results if r["toNextFrameBeginMs"] is not None]),
            "eventTimingDurationMs": dist([r["eventTimingDurationMs"] for r in results if r["eventTimingDurationMs"] is not None]),
            "framesUntilMoved": dist([r["framesUntilMoved"] for r in results]),
            "ticksBeforeMoved": dist([r["ticksBeforeMoved"] for r in results])}


def move_rotate(session, seconds, trace=None, browser=None):
    page = session.page
    box = page.locator("#world").bounding_box()
    x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
    session.take()
    if trace:
        browser.start_tracing(page=page, path=str(trace), categories=TRACE_CATEGORIES)
    page.keyboard.down("KeyW")
    page.mouse.move(x, y)
    page.mouse.down()
    started = time.monotonic()
    steps = int(seconds * 30)
    for step in range(steps):
        mouse_x = x + 200 * ((step % 60) / 60 - 0.5)
        if session.backend:
            # Use the same input clock for the two renderers. Slow Playwright round trips
            # can skip an input, but they must not make the character run for twice as long.
            deadline = started + (step + 1) / 30
            if time.monotonic() < deadline:
                page.mouse.move(mouse_x, y)
                time.sleep(max(0, deadline - time.monotonic()))
        else:
            page.mouse.move(mouse_x, y, steps=1)
            page.wait_for_timeout(33)
    page.mouse.up()
    page.keyboard.up("KeyW")
    elapsed = time.monotonic() - started
    sample = session.take()
    if trace:
        browser.stop_tracing()
    return summarize(sample, elapsed)


def view(session, name, seconds):
    if isinstance(name, tuple):
        session.page.evaluate("([eye, target]) => window.__valeDebug.flyToPose(eye, target)", list(name))
    else:
        session.page.evaluate("name => window.__valeDebug.flyTo(name)", name)
    session.frames(30)
    session.page.wait_for_timeout(1500)
    result = summarize(session.record(seconds), seconds)
    session.page.evaluate("window.__valeDebug.follow()")
    return result


def memory(session):
    """The page's memory after the scenarios (#1381): V8 heap (CDP `Performance.getMetrics`), three's live GPU
    resources and the startup marks. The browser's GPU process memory is not visible to the page."""
    cdp = session.context.new_cdp_session(session.page)
    cdp.send("Performance.enable")
    metrics = {m["name"]: m["value"] for m in cdp.send("Performance.getMetrics")["metrics"]}
    cdp.detach()
    mb = lambda name: round(metrics[name] / 2**20, 1) if name in metrics else None
    return {"jsHeapUsedMB": mb("JSHeapUsedSize"), "jsHeapTotalMB": mb("JSHeapTotalSize"),
            "domNodes": metrics.get("Nodes"),
            "renderer": None if session.backend == "webgpu" else session.page.evaluate("window.__valeDebug.rendererMemory?.() ?? null"),
            "loading": session.page.evaluate("(() => { const r = window.__valeDebug.loadingReport?.();"
                                             " return r ? { marks: r.marks } : null; })()")}


def entry_visits(browser, url, args, server):
    """Compare the first visit and a cache-warm reload without enabling frame profiling."""
    for kind in server.transfer:
        server.transfer[kind] = 0
    # `--trace`: one Chromium trace of both visits, from page open (#1919), for the longest main-thread tasks.
    trace = None
    if args.trace:
        args.trace.mkdir(parents=True, exist_ok=True)
        trace = args.trace / f"entry-{args.renderer}.trace.json"
        browser.start_tracing(path=str(trace), categories=TRACE_CATEGORIES)
    session = Session(browser, url, *args.size, 1, renderer=args.renderer, entry=True)
    page = session.page

    def checkpoint(name):
        tasks = [duration for _, duration in page.evaluate("window.__longTasks.splice(0)")]
        # The longest animation frames since the last checkpoint with their scripts, to attribute a long task (#1919).
        frames = sorted(page.evaluate("window.__probe.loaf.splice(0)"), key=lambda e: -e["duration"])[:6]
        loading = page.evaluate("window.__valeDebug.loadingReport()")
        # The load graph's whole export (#1810) is stored beside the report; the report keeps its summary.
        graph = loading.pop("loadGraph", None)
        if graph is not None:
            loading["loadGraph"] = graph.get("summary")
            if args.out:
                path = args.out.parent / f"load-graph-{name}.json"
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(json.dumps(graph))
                loading["loadGraphFile"] = str(path)
        with server.transfer_lock:
            transferred = dict(server.transfer)
        graphics = page.evaluate(GRAPHICS)
        return {
            "transferBytes": transferred,
            "longTasks": {"count": len(tasks), "maxMs": round(max(tasks, default=0), 2),
                          "totalMs": round(sum(tasks), 2), "over100Ms": sum(1 for t in tasks if t > 100)},
            "longestAnimationFrames": [{k: (round(v) if isinstance(v, float) else v) for k, v in e.items()} for e in frames],
            "worldLoading": loading,
            "backend": graphics["backend"],
            "webgpuWarmup": graphics["gpu"]["entry"]["warm"] if graphics["gpu"] else None,
            "webgpuPendingArt": graphics["gpu"]["pendingArt"] if graphics["gpu"] else None,
        }

    visits = {}
    try:
        for visit in ("cold", "reload"):
            if visit == "cold":
                selection = session.cold_selection_s
            else:
                session.errors.clear()
                with server.transfer_lock:
                    for kind in server.transfer:
                        server.transfer[kind] = 0
                selection = session.navigate(reload=True)
            picker = checkpoint(f"{visit}-picker")
            started_waiting = time.monotonic()
            if args.entry == "warmed":
                if args.renderer == "webgpu":
                    page.wait_for_function(f"{GRAPHICS}.gpu?.entry.warm.state === 2", timeout=120_000)
                else:
                    page.wait_for_function("""() => {
                      const r = window.__valeDebug.loadingReport();
                      return r.art.total > 0 && r.art.loaded === r.art.total && r.prebuild?.prepared;
                    }""", timeout=120_000)
            wait = time.monotonic() - started_waiting
            clicked = time.monotonic()
            session.enter_world()
            page.wait_for_function("window.__valeDebug.loadingReport().playableMs !== null")
            from_enter = time.monotonic() - clicked
            entered = checkpoint(f"{visit}-first-frame")
            page.wait_for_timeout(8_000)
            later = checkpoint(f"{visit}-after-8s")
            if later["backend"] != args.renderer:
                raise RuntimeError(f"Requested {args.renderer}, drew with {later['backend']}")
            visits[visit] = {
                "selectionSeconds": selection, "pickerWaitSeconds": round(wait, 2),
                "enterToWorldSeconds": round(from_enter, 2), "picker": picker,
                "firstFrame": entered, "afterEightSeconds": later,
                "memory": memory(session), "pageErrors": list(session.errors),
            }
    finally:
        session.close()
        if trace:
            browser.stop_tracing()
    if trace:
        visits["trace"] = analyze_trace(trace, top=15)
    return visits


CREATOR_PROBE = r"""(() => {
  // The creator journey (#855): every presented frame's rAF timestamp, long tasks and long animation frames with their
  // scripts, stamped with the journey phase that was running.
  const probe = window.__creator = { phase: "load", raf: [], tasks: [], loaf: [] };
  const tick = (t) => { probe.raf.push([probe.phase, t]); requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) probe.tasks.push([probe.phase, e.startTime, e.duration]);
    }).observe({ type: "longtask", buffered: true });
  } catch {}
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        probe.loaf.push({ phase: probe.phase, start: e.startTime, duration: e.duration, blocking: e.blockingDuration,
          render: e.renderStart ? e.startTime + e.duration - e.renderStart : 0, style: e.styleAndLayoutStart ? e.startTime + e.duration - e.styleAndLayoutStart : 0,
          scripts: [...(e.scripts ?? [])].sort((a, b) => b.duration - a.duration).slice(0, 4).map((s) => ({ invoker: s.invoker, duration: Math.round(s.duration),
            source: `${s.sourceFunctionName || "?"} ${(s.sourceURL || "").split("/").pop()}:${s.sourceCharPosition}` })) });
      }
    }).observe({ type: "long-animation-frame", buffered: true });
  } catch {}
  const stage = () => window.__valeDebug?.selectionStage?.() ?? {};
  // Resolves at the first frame after `since` that draws the selected look in full: input to visible change.
  probe.settle = (since, timeout = 20000) => new Promise((resolve) => {
    const check = () => {
      const s = stage();
      if (s.model === "ready" && s.outfit && !s.lookLoading) { resolve(Math.round(performance.now() - since)); return; }
      if (performance.now() - since > timeout) { resolve(null); return; }
      requestAnimationFrame(check);
    };
    requestAnimationFrame(check);
  });
  probe.act = (selector, value) => {
    const since = performance.now();
    const element = document.querySelector(selector);
    if (!element) return null;
    if (value !== undefined) { element.value = value; element.dispatchEvent(new Event("change", { bubbles: true })); }
    else element.click();
    return since;
  };
})();"""

# The creator journey's phases, in order. Each is reported apart: frame pacing, missed refresh intervals, long tasks.
CREATOR_PHASES = ["idle", "drag", "classes", "sex", "hair-rapid", "hair-each", "face", "next-back", "randomize", "cancel"]


def frame_pacing(stamps, refresh_ms):
    intervals = [b - a for a, b in zip(stamps, stamps[1:])]
    missed = sum(max(0, round(i / refresh_ms) - 1) for i in intervals)
    return {"frames": len(stamps), "intervalMs": dist(intervals),
            "missedRefreshIntervals": missed, "intervalsOver25Ms": sum(1 for i in intervals if i > 25),
            "intervalsOver50Ms": sum(1 for i in intervals if i > 50)}


def creator_journey(browser, url, args):
    """Character selection and creation while the world prepares behind it (#855, 2026-12-04 follow-up).

    From the moment the figure shows (`vale:character-shown`), without waiting for Enter World: idle turntable, a
    pointer drag, every class, both sexes, rapid and settled hairstyle changes, face selects, next/back through the
    creator steps, Randomize, and Cancel. Each phase reports rAF intervals (p50/p95/p99), missed refresh intervals
    (an interval of n refresh periods misses n − 1), long tasks, the longest animation frames with their scripts, and
    for appearance changes the time from the input to the first frame drawing the whole selected look."""
    context = browser.new_context(viewport={"width": args.size[0], "height": args.size[1]}, device_scale_factor=1)
    context.add_init_script(CREATOR_PROBE)
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(f"{error} {(getattr(error, 'stack', '') or '')[:400]}"))
    target = url + "?debug" + (f"&renderer={args.renderer}" if args.renderer else "") + QUALITY_QUERY
    tracing = bool(args.trace)
    if tracing:
        args.trace.mkdir(parents=True, exist_ok=True)
        browser.start_tracing(page=page, path=str(args.trace / "creator-trace.json"), categories=TRACE_CATEGORIES)
    page.goto(target, wait_until="domcontentloaded")
    page.wait_for_function("performance.getEntriesByName('vale:character-shown', 'mark').length === 1", timeout=180_000)
    shown_ms = page.evaluate("performance.getEntriesByName('vale:character-shown', 'mark')[0].startTime")
    settles = {}
    # With --creator-cpu, one V8 sampling profile per phase, so a phase's stutter is attributed to its own work.
    profiles, current = {}, [None]
    cdp = context.new_cdp_session(page) if args.creator_cpu else None
    if cdp:
        cdp.send("Profiler.enable")
        cdp.send("Profiler.setSamplingInterval", {"interval": 200})

    def phase(name):
        if cdp:
            if current[0] is not None:
                profiles[current[0]] = profile_summary(cdp.send("Profiler.stop")["profile"], rows=12)
            if name in CREATOR_PHASES:
                cdp.send("Profiler.start")
            current[0] = name
        page.evaluate("name => { window.__creator.phase = name; }", name)

    def settle(name, selector, value=None):
        result = page.evaluate("""async ([selector, value]) => {
          const since = window.__creator.act(selector, value ?? undefined);
          return since === null ? null : await window.__creator.settle(since);
        }""", [selector, value])
        settles.setdefault(name, []).append(result)

    def offered(container):
        """The options this body offers in `container`: shown and enabled (a style it lacks is hidden)."""
        buttons = page.locator(f"{container} button")
        return [f"{container} button:nth-child({i + 1})" for i in range(buttons.count())
                if buttons.nth(i).is_visible() and buttons.nth(i).is_enabled()]

    def rapid(selectors, gap_ms=120):
        since = None
        for selector in selectors:
            since = page.evaluate("s => window.__creator.act(s)", selector)
            page.wait_for_timeout(gap_ms)
        return page.evaluate("since => window.__creator.settle(since)", since) if since is not None else None

    def journey():
        phase("idle")
        page.wait_for_timeout(4000)
        phase("drag")
        box = page.locator("#preview-surface").bounding_box()
        cx, cy = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        page.mouse.move(cx, cy)
        page.mouse.down()
        for step in range(90):
            page.mouse.move(cx + 120 * math.sin(step / 14), cy)
            page.wait_for_timeout(33)
        page.mouse.up()
        phase("classes")
        page.locator("#create-character").click()
        for klass in ["ranger", "arcanist", "necromancer", "rogue", "cleric", "druid", "warden"]:
            settle("class", f'input[name="characterClass"][value="{klass}"]')
        page.locator("#creation-next").click()
        phase("sex")
        settle("sex", 'input[name="characterSex"][value="female"]')
        settle("sex", 'input[name="characterSex"][value="male"]')
        phase("hair-rapid")
        page.locator("#creation-rail button").nth(3).click()
        hair = offered("#hair-options")
        settles["hairRapidLastToVisible"] = [rapid(hair + hair[:1])]
        phase("hair-each")
        for selector in hair:
            settle("hair", selector)
        for selector in offered("#hair-colors")[:6]:
            settle("hairColor", selector)
        phase("face")
        page.locator("#creation-rail button").nth(2).click()
        for select in page.locator("select[data-face-feature]").all():
            feature = select.get_attribute("data-face-feature")
            for option in select.locator("option").all():
                settle("face", f'select[data-face-feature="{feature}"]', option.get_attribute("value"))
        page.locator("#creation-rail button").nth(1).click()
        phase("next-back")
        for _ in range(3):
            page.locator("#creation-next").click()
            page.wait_for_timeout(250)
            page.locator("#creation-back").click()
            page.wait_for_timeout(250)
        page.locator("#creation-back").click()
        page.wait_for_timeout(250)
        page.locator("#creation-next").click()
        phase("randomize")
        for _ in range(4):
            settle("randomize", "#creator-random")
        phase("cancel")
        page.locator("#cancel-character-creation").click()
        if page.locator("#creation-discard-confirm").is_visible():
            page.locator("#creation-discard-confirm").click()
        settle("cancel", "#preview-surface")
        page.wait_for_timeout(1500)
        phase("done")

    journey()
    if cdp:
        cdp.detach()
    data = page.evaluate("""() => ({ raf: window.__creator.raf, tasks: window.__creator.tasks, loaf: window.__creator.loaf,
      marks: window.__valeDebug.loadingReport().marks, enterEnabled: !document.querySelector('#enter-world')?.disabled })""")
    if tracing:
        browser.stop_tracing()
    context.close()
    # The display's refresh period: the most common short interval (60 Hz → 16.7 ms).
    short = sorted(b - a for (_, a), (_, b) in zip(data["raf"], data["raf"][1:]) if b - a < 40)
    refresh = short[len(short) // 2] if short else 1000 / 60
    phases = {}
    for name in ["load", *CREATOR_PHASES]:
        stamps = [t for p, t in data["raf"] if p == name]
        tasks = [d for p, _, d in data["tasks"] if p == name]
        loaf = sorted((e for e in data["loaf"] if e["phase"] == name), key=lambda e: -e["duration"])
        phases[name] = {**frame_pacing(stamps, refresh),
                        "longTasks": {"count": len(tasks), "maxMs": round(max(tasks, default=0)), "totalMs": round(sum(tasks)),
                                      "over100Ms": sum(1 for t in tasks if t > 100)},
                        "longestAnimationFrames": [{k: (round(v) if isinstance(v, float) else v) for k, v in e.items() if k != "phase"} for e in loaf[:3]]}
    every = [t for p, t in data["raf"] if p in CREATOR_PHASES]
    # The 1.5 s from the first selection prebuild prepare's start (`vale:prebuild-prepare`), whatever phase runs then:
    # its programs compile and link behind the turntable (#855).
    started = data["marks"].get("prebuild-prepare")
    after_prepare = None
    if started is not None:
        window = [t for _, t in data["raf"] if started <= t <= started + 1500]
        after_prepare = {"startMs": started, **frame_pacing(window, refresh),
                         "phases": sorted({p for p, t in data["raf"] if started <= t <= started + 1500})}
    return {
        "refreshMs": round(refresh, 2), "characterShownMs": round(shown_ms), "enterEnabledAtEnd": data["enterEnabled"],
        "overall": frame_pacing(every, refresh), "phases": phases, "afterFirstPrepare": after_prepare,
        "inputToVisibleMs": {k: {"values": v, **dist([x for x in v if x is not None])} for k, v in settles.items()},
        "marks": data["marks"], "cpuProfiles": profiles, "pageErrors": errors,
        "trace": analyze_trace(args.trace / "creator-trace.json", top=15) if tracing else None,
    }


COMBAT_SCENARIO = "arcanist-pack"


def combat(browser, url, args, width, height):
    """Combat (#1381): the `arcanist-pack` review scenario, a level 8 Arcanist at Wolfrun Woods' edge facing the wolf
    pack. W pulls the pack, then Tab and the first action-bar keys cast into it while the frames are recorded."""
    session = Session(browser, url, width, height, 1, scenario=COMBAT_SCENARIO, renderer=args.renderer)
    loaded = session.cold_selection_s
    page = session.page
    page.locator("#world").focus()
    session.warm()
    page.keyboard.down("KeyW")
    page.wait_for_timeout(2500)
    page.keyboard.up("KeyW")
    session.take()
    started = time.monotonic()
    while time.monotonic() - started < args.seconds:
        for key in ("Tab", "Digit1", "Digit2", "Digit3"):
            page.keyboard.press(key)
            page.wait_for_timeout(250)
    elapsed = time.monotonic() - started
    result = summarize(session.take(), elapsed)
    result["scenario"] = COMBAT_SCENARIO
    result["hudVisibleSeconds"] = loaded
    result["projectedUnits"] = page.evaluate("(window.__valeDebug.projectedUnits?.() ?? []).length")
    result["memory"] = memory(session)
    result["pageErrors"] = session.errors
    session.close()
    return result


def cpu_profile(session, action):
    """A V8 sampling profile while `action()` runs: self and inclusive time per function."""
    cdp = session.context.new_cdp_session(session.page)
    cdp.send("Profiler.enable")
    cdp.send("Profiler.setSamplingInterval", {"interval": 200})
    cdp.send("Profiler.start")
    action()
    profile = cdp.send("Profiler.stop")["profile"]
    cdp.detach()
    return profile_summary(profile)


def profile_summary(profile, rows=25):
    """Self and inclusive time per function of a V8 CPU profile, in milliseconds and as percentages of the sampled time."""
    nodes = {node["id"]: node for node in profile["nodes"]}
    parent = {child: node["id"] for node in profile["nodes"] for child in node.get("children", [])}

    def label(node):
        frame = node["callFrame"]
        url = frame["url"].rsplit("/", 1)[-1]
        return f'{frame["functionName"] or "(anonymous)"} {url}:{frame["lineNumber"] + 1}' if url else frame["functionName"]

    total = sum(profile["timeDeltas"]) / 1000
    own, inclusive = {}, {}
    for sample, delta in zip(profile["samples"], profile["timeDeltas"]):
        ms = delta / 1000
        own[label(nodes[sample])] = own.get(label(nodes[sample]), 0) + ms
        seen, current = set(), sample
        while current is not None:
            name = label(nodes[current])
            if name not in seen:
                seen.add(name)
                inclusive[name] = inclusive.get(name, 0) + ms
            current = parent.get(current)

    def top(table):
        return [{"function": k, "ms": round(v), "percent": round(100 * v / total, 1)} for k, v in sorted(table.items(), key=lambda kv: -kv[1])[:rows]]
    return {"sampledMs": round(total), "self": top(own), "inclusive": top(inclusive)}


def analyze_trace(path, top=5):
    """Thread busy time and the `top` longest renderer-main tasks inside the traced window."""
    data = json.loads(Path(path).read_text())
    events = data["traceEvents"] if isinstance(data, dict) else data
    names = {}
    for e in events:
        if e.get("ph") == "M" and e.get("name") == "thread_name":
            names[(e["pid"], e["tid"])] = e["args"]["name"]
    complete = [e for e in events if e.get("ph") == "X" and "dur" in e]
    if not complete:
        return {"error": "no complete events"}
    start = min(e["ts"] for e in complete)
    end = max(e["ts"] + e["dur"] for e in complete)
    window = (end - start) / 1000
    intervals, gc, longest = {}, {}, []
    for e in complete:
        thread = names.get((e["pid"], e["tid"]), "?")
        if e.get("cat") == "toplevel":
            intervals.setdefault(thread, []).append((e["ts"], e["ts"] + e["dur"]))
            if thread == "CrRendererMain":
                longest.append(e)
        if "GC" in e["name"] and thread == "CrRendererMain" and e["name"] in ("MajorGC", "MinorGC", "V8.GC_SCAVENGER", "V8.GC_MARK_COMPACTOR", "BlinkGC.AtomicPhase"):
            gc[e["name"]] = gc.get(e["name"], 0) + e["dur"] / 1000
    busy = {}
    for thread, spans in intervals.items():
        # Nested top-level tasks count once: the union of their spans.
        total, reach = 0, None
        for begin, finish in sorted(spans):
            if reach is None or begin > reach:
                total += finish - begin
                reach = finish
            elif finish > reach:
                total += finish - reach
                reach = finish
        busy[thread] = total / 1000
    renderer_main = [e for e in complete if names.get((e["pid"], e["tid"])) == "CrRendererMain"]
    tops = []
    outermost, reach = [], None
    for task in sorted(longest, key=lambda e: (e["ts"], -e["dur"])):
        if reach is None or task["ts"] >= reach:
            outermost.append(task)
            reach = task["ts"] + task["dur"]
    for task in sorted(outermost, key=lambda e: -e["dur"])[:top]:
        wrappers = {"ThreadControllerImpl::RunTask", "ProxyMain::BeginMainFrame", "FireAnimationFrame", "v8.callFunction", "FunctionCall", "RunTask"}
        within = [c for c in renderer_main if c is not task and c["pid"] == task["pid"]
                  and c["ts"] >= task["ts"] and c["ts"] + c["dur"] <= task["ts"] + task["dur"]]
        inner = [c for c in within if c["name"] not in wrappers]
        # The script the task ran (#1919): its longest function calls with their source.
        calls = sorted((c for c in within if c["name"] == "FunctionCall"), key=lambda c: -c["dur"])[:3]
        by_name = {}
        for c in inner:
            by_name[c["name"]] = by_name.get(c["name"], 0) + c["dur"] / 1000
        def source(call):
            data = call.get("args", {}).get("data", {})
            return {"ms": round(call["dur"] / 1000, 1), "function": data.get("functionName") or "?",
                    "url": (data.get("url") or "").split("/")[-1], "line": data.get("lineNumber")}
        tops.append({"ms": round(task["dur"] / 1000, 2), "atMs": round((task["ts"] - start) / 1000),
                     "eventsByName": {k: round(v, 1) for k, v in sorted(by_name.items(), key=lambda kv: -kv[1])[:8]},
                     "calls": [source(c) for c in calls]})
    # Synchronous round trips to the GPU process (e.g. three.js reading a program's link status).
    waits = [e for e in renderer_main if e["name"] == "ImplementationBase::WaitForCmd"]
    return {
        "rendererMainSyncGpuWaits": {"count": len(waits), "ms": round(sum(e["dur"] for e in waits) / 1000, 1),
                                     "maxMs": round(max((e["dur"] for e in waits), default=0) / 1000, 1)},
        "windowMs": round(window),
        "busyPercent": {thread: round(100 * ms / window, 1) for thread, ms in sorted(busy.items(), key=lambda kv: -kv[1])[:8]},
        "rendererMainGcMs": {k: round(v, 1) for k, v in gc.items()},
        "longestRendererMainTasks": tops,
    }


FILL_RATIO = 0.5
FILL_SCENARIOS = ["idle", "move-rotate", "dense-woods", "dense-hub"]


def fill_test(browser, url, args, full):
    """The gameplay scenarios again at pixel ratio `FILL_RATIO` (#1106): a pass whose GPU time falls with the pixel
    count (a quarter at 0.5) is fill-bound, one that stays is vertex- or draw-bound. The sun cascades and local shadow
    maps keep their size, so they are the control."""
    session = Session(browser, url, *args.size, FILL_RATIO, args.activity)
    session.enter_world()
    session.warm()
    reduced = {"idle": summarize(session.record(args.seconds), args.seconds),
               "move-rotate": move_rotate(session, args.seconds)}
    if not args.activity:
        for name, viewpoint in (("dense-woods", "woods"), ("dense-hub", "hub")):
            reduced[name] = view(session, viewpoint, args.seconds)
    display = {"viewport": list(args.size), "deviceScaleFactor": FILL_RATIO, **session.renderer()}
    errors = session.errors
    session.close()

    def p50(summary, field):
        return {key: value["p50"] for key, value in (summary.get(field) or {}).items()}
    comparison = {}
    for name, small in reduced.items():
        if name not in full or not isinstance(small.get("gpuByPass"), dict):
            continue
        whole, part = full[name], small
        rows = {}
        for field in ("gpuByPass", "gpuByLabel"):
            a, b = p50(whole, field), p50(part, field)
            rows[field] = {key: {"p50": [a.get(key), b.get(key)],
                                 "ratio": round(b[key] / a[key], 2) if a.get(key) and b.get(key) is not None else None}
                           for key in dict.fromkeys([*a, *b])}
        comparison[name] = {"gpuMsP50": [whole["gpuMs"]["p50"], part["gpuMs"]["p50"]], **rows}
    return {"pixelRatios": [1, FILL_RATIO], "display": display, "comparison": comparison, "scenarios": reduced, "pageErrors": errors}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, help="write the JSON report here as well as stdout")
    parser.add_argument("--trace", type=Path, help="directory for the move-rotate Chromium trace")
    parser.add_argument("--seconds", type=float, default=6.0)
    parser.add_argument("--channel", default="chromium",
                        help="Playwright browser channel, e.g. chrome (default chromium: new headless, not the headless shell)")
    parser.add_argument("--headed", action="store_true")
    parser.add_argument("--renderer", choices=["webgl2", "webgpu"],
                        help="force a renderer and enable comparable animation-callback measurements")
    parser.add_argument("--entry", choices=["immediate", "warmed"],
                        help="measure picker and world entry on a first visit and a cache-warm reload")
    parser.add_argument("--no-sweep", action="store_true", help="skip the viewport/pixel-ratio sweep")
    parser.add_argument("--fill-test", action="store_true",
                        help=f"also profile idle, move-rotate, dense-woods and dense-hub at pixel ratio {FILL_RATIO}, per GPU pass")
    parser.add_argument("--activity", choices=["battle-royale"],
                        help="profile the Battle Royale practice arena (#552) instead of Greyhaven")
    parser.add_argument("--angle", choices=sorted(ANGLE_ARGS), default="vulkan",
                        help="ANGLE backend (default vulkan; gl needs a display, headless it falls back to software; gl-egl needs none)")
    parser.add_argument("--budgets", type=Path,
                        help="check the scenarios against this runtime budget file's browser section "
                             "(.performance/runtime.json, #1256): a ceiling crossed exits non-zero")
    parser.add_argument("--baseline", type=Path,
                        help="with --budgets, warn on regressions against these values (.performance/browser-baseline.json)")
    parser.add_argument("--write-baseline", type=Path, help="with --budgets, write the measured values here as a baseline")
    parser.add_argument("--size", type=lambda value: tuple(int(part) for part in value.split("x")), default=(1440, 900),
                        help="viewport of the main run, <width>x<height> (default 1440x900, the budgets' size)")
    parser.add_argument("--quality", choices=["low", "medium", "high"],
                        help="draw this graphics preset (#1383) instead of the one the page suggests for the GPU")
    parser.add_argument("--combat", action="store_true",
                        help=f"also profile combat: the {COMBAT_SCENARIO} review scenario, pulling the wolf pack and casting")
    parser.add_argument("--creator", action="store_true",
                        help="measure only the character creator journey while the world prepares (#855): frame pacing, "
                             "long tasks and input to visible change per phase; --trace adds a Chromium trace")
    parser.add_argument("--creator-cpu", action="store_true", help="with --creator, also take one V8 sampling profile per phase (its phase switches cost ~200 ms each)")
    args = parser.parse_args()
    if args.creator and (args.entry or args.activity or args.combat or args.fill_test or args.budgets):
        parser.error("--creator measures the creator journey alone")
    if args.budgets and args.activity:
        parser.error("--budgets covers the Greyhaven scenarios; leave out --activity")
    if args.budgets and args.size != (1440, 900):
        parser.error("--budgets are measured at 1440x900; leave out --size")
    if args.combat and args.activity:
        parser.error("--combat is a Greyhaven review scenario; leave out --activity")
    if args.renderer == "webgpu" and (args.combat or args.activity or args.fill_test or args.budgets):
        parser.error("these workloads require WebGL 2")
    if args.entry and (not args.renderer or args.activity or args.combat or args.fill_test or args.budgets):
        parser.error("--entry requires --renderer and measures Greyhaven startup alone")
    global QUALITY_QUERY
    QUALITY_QUERY = f"&quality={args.quality}" if args.quality else ""
    # Both halves of a paired `--renderer` run use the same Chromium configuration, WebGPU on.
    # The page selects its renderer.
    gpu_args = GPU_FLAGS(webgpu=bool(args.renderer), angle=args.angle)
    if not args.renderer:
        gpu_args += ANGLE_ARGS[args.angle]
    # The arena's overview: the whole fortress from above its south side.
    overview = ((0, 70, -150), (0, 0, 0)) if args.activity else "vale"

    if not (DIST / "index.html").is_file():
        raise SystemExit("Build the production web bundle first (cd web && bun run build).")
    server = serve_dist(handler=Handler)
    if args.entry:
        # Set before the first page load, so no request sees the server without them.
        server.transfer = {"art": 0, "other": 0}
        server.transfer_lock = threading.Lock()
    url = server.url
    # Other work on the machine inflates every CPU phase alike; the load is part of the record.
    report = {"source": "scripts/profile-browser.py", "cpus": os.cpu_count(), "loadAverageAtStart": [round(x, 1) for x in os.getloadavg()],
              "scenarios": {}, "sweep": []}
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(headless=not args.headed, channel=args.channel, args=gpu_args)
        report["browser"] = {"version": browser.version, "channel": args.channel,
                             "headless": not args.headed, "args": gpu_args}
        cdp = browser.new_browser_cdp_session()
        gpu_info = cdp.send("SystemInfo.getInfo")["gpu"]
        report["browser"]["gpu"] = {"devices": gpu_info["devices"], "features": gpu_info["featureStatus"]}
        cdp.detach()
        # Before the game loads: on a software rasterizer the page alone takes minutes.
        renderer = webgl_renderer(browser)
        if SOFTWARE_RENDERERS.search(renderer or ""):
            raise SystemExit(f"Chromium renders in software ({renderer}), not on the GPU: "
                             f"try another --angle than {args.angle}, or --headed on a display.")
        report["activity"] = args.activity or "greyhaven"
        if args.creator:
            report["creator"] = {"renderer": args.renderer or "default", "viewport": list(args.size),
                                 **creator_journey(browser, url, args)}
        elif args.entry:
            report["entry"] = {"renderer": args.renderer, "policy": args.entry, "viewport": list(args.size),
                               "visits": entry_visits(browser, url, args, server)}
        else:
            profile_world(browser, url, args, report, overview)
        browser.close()
    report["loadAverageAtEnd"] = [round(x, 1) for x in os.getloadavg()]
    server.shutdown()
    failed = False
    if args.budgets:
        # Runtime budgets (#1256): a ceiling crossed fails the run, a regression against the baseline warns.
        budgets = json.loads(args.budgets.read_text())
        result = runtime_budget.check(budgets, "browser", report["scenarios"], runtime_budget.load_baseline(args.baseline))
        report["budgets"] = {"file": str(args.budgets), "baseline": str(args.baseline) if args.baseline else None, **result}
        failed = bool(result["errors"])
        if args.write_baseline:
            document = runtime_budget.values_document("browser", result, renderer=report["display"].get("renderer"),
                                                      viewport=report["display"]["viewport"], browser=report["browser"]["version"])
            args.write_baseline.parent.mkdir(parents=True, exist_ok=True)
            args.write_baseline.write_text(json.dumps(document, indent=2) + "\n")
    text = json.dumps(report, indent=2)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text)
    print(text)
    if failed:
        sys.exit(1)


def profile_world(browser, url, args, report, overview):
    session = Session(browser, url, *args.size, 1, args.activity, renderer=args.renderer)
    report["coldSelectionSeconds"] = session.cold_selection_s
    session.frames(60)
    if args.activity:
        session.enter_world()
        session.frames(10)
    elif args.renderer:
        session.enter_world()
    else:
        report["scenarios"]["selection-keys"] = selection_keys(session)
    report["display"] = {"viewport": list(args.size), "deviceScaleFactor": 1, **session.renderer()}
    report["graphics"] = session.page.evaluate("window.__graphicsQuality?.() ?? null")
    session.warm(8.0 if args.renderer else 3.0)
    if not args.activity and args.renderer != "webgpu":
        kit = session.page.evaluate("window.__valeDebug.outpost()") or {}
        report["outpostKit"] = {"loaded": kit.get("loaded"), "wornMaterials": kit.get("worn"), "textureBytes": kit.get("textureBytes"),
                                "downloadBytes": sum(session.outpost_files.values()), "downloadFiles": len(session.outpost_files)}
    report["scenarios"]["idle"] = summarize(session.record(args.seconds), args.seconds)
    report["scenarios"]["idle"]["cpuProfile"] = cpu_profile(session, lambda: session.page.wait_for_timeout(args.seconds * 1000))
    trace = None
    if args.trace:
        args.trace.mkdir(parents=True, exist_ok=True)
        trace = args.trace / "move-rotate.trace.json"
    report["scenarios"]["move-rotate"] = move_rotate(session, args.seconds, trace, browser)
    if trace:
        report["scenarios"]["move-rotate"]["trace"] = {"path": str(trace), **analyze_trace(trace)}
    if not args.renderer:
        report["scenarios"]["key-to-motion"] = key_to_motion(session)
    views = [("overview", overview)] if args.activity else [
        ("dense-woods", "woods"), ("dense-hub", "hub"),
        ("western-lake", "lake"), ("overview", overview),
    ]
    for name, viewpoint in views:
        report["scenarios"][name] = view(session, viewpoint, args.seconds)
    report["pageErrors"] = session.errors
    if args.renderer:
        report["graphicsBackend"] = session.page.evaluate(GRAPHICS)
        if report["graphicsBackend"]["backend"] != args.renderer:
            raise RuntimeError(f"Requested {args.renderer}, drew with {report['graphicsBackend']['backend']}")
    # The exports called most since the module was instantiated (#1256): what each frame's crossings are.
    totals = session.page.evaluate("window.__valeProfile.wasmBoundary?.() ?? null")
    report["wasmBoundary"] = totals and {"counted": totals["counted"], "topExports": totals["exports"][:20]}
    report["memory"] = memory(session)
    session.close()
    if args.combat:
        report["scenarios"]["combat"] = combat(browser, url, args, *args.size)
    if args.fill_test:
        report["fillTest"] = fill_test(browser, url, args, report["scenarios"])
    if not args.no_sweep:
        for width, height, scale in SWEEP:
            sweep = Session(browser, url, width, height, scale, args.activity, renderer=args.renderer)
            sweep.enter_world()
            sweep.warm()
            idle = summarize(sweep.record(args.seconds / 2), args.seconds / 2)
            seen = view(sweep, overview, args.seconds / 2)
            report["sweep"].append({"viewport": [width, height], "deviceScaleFactor": scale, **sweep.renderer(),
                                    "idle": {k: idle.get(k) for k in ("fps", "rafIntervalMs", "cpuFrameMs", "gpuMs")},
                                    "overview": {k: seen.get(k) for k in ("fps", "rafIntervalMs", "cpuFrameMs", "gpuMs", "drawCallsPerFrame")},
                                    "pageErrors": sweep.errors})
            sweep.close()


if __name__ == "__main__":
    main()
