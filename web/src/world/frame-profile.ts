import type * as THREE from "three";

/**
 * Opt-in gameplay frame profile (#546), enabled by `?profile` and read by
 * `scripts/profile-browser.py`. Each world frame is split into CPU phases timed with
 * `performance.now()`; the zone advance is also a `runtime-profiler:js-to-wasm:zone-advance`
 * User Timing measure so a Chromium trace attributes it. Without `?profile` every call is one
 * null check, and profiling only reads clocks and three's draw counters: it never changes
 * input, ticks or drawing. Each render pass's draw calls and triangles are counted, and the
 * main pass's by contributor (`profileRenderPasses`). Where the browser exposes
 * `EXT_disjoint_timer_query_webgl2`, each render pass's GPU time is measured too (#1106,
 * `GpuPassTimer`): timer queries in sequence, never nested.
 *
 * The phases are main-thread CPU times. Compositor presentation happens after `render`
 * returns and is not visible here; the harness reads it from the trace.
 */
export const FRAME_PHASES = ["input", "simulation", "projection", "units", "scene", "render", "hud"] as const;
export type FramePhase = (typeof FRAME_PHASES)[number];

export type FrameFacts = {
  /** Zone ticks the frame advanced (60 Hz fixed step). */
  ticks: number;
  /** The viewer's drawn feet position, to find the first frame that shows a keypress. */
  viewer: [number, number];
  /** Camera orbit heading in radians. */
  heading: number;
  nodes: number;
  instanceBatches: number;
  /** The renderer's resource churn this frame: meshes, geometries and materials created, instance batches uploaded. */
  created: { objects: number; geometries: number; materials: number; instanceUploads: number };
};

/** Draw calls and triangles of one render pass, as three's `renderer.info` counts them. */
export type PassDraws = { pass: string; calls: number; triangles: number };
/** One main-pass contributor: the drawn mesh's nearest name (digits folded) and its material. */
export type DrawContributor = { key: string; calls: number; triangles: number };

export type ProfiledFrame = FrameFacts & {
  /** The frame's render passes in draw order (sun cascades, local shadows, main, post). */
  passes: PassDraws[];
  /** The main pass's draws by contributor. */
  mainDraws: DrawContributor[];
  /** The sun cascades' and local shadow views' draws by contributor (without material: they draw the shadow one). */
  shadowDraws: DrawContributor[];
  /** The `requestAnimationFrame` timestamp. */
  raf: number;
  /** `performance.now()` when the frame callback started and finished. */
  start: number;
  end: number;
  /** Milliseconds per phase; their sum is `end - start`. */
  phases: Record<FramePhase, number>;
  /**
   * GPU milliseconds per render pass (#1106), labelled like `passes` and, in the main passes, by what draws
   * (`main-opaque:grass`, …); their sum is the lighting's whole frame. `null` when not measured (no
   * `EXT_disjoint_timer_query_webgl2`, or no lit frame), `"disjoint"` when the GPU timer reported a disjoint period.
   */
  gpu: Record<string, number> | "pending" | "disjoint" | null;
  /**
   * Main-thread milliseconds while each `gpu` label was being timed: the time to issue its commands. A timer query
   * measures from when the GPU reaches its begin to when it reaches its end, including any wait for the commands
   * between, so a label whose GPU time is about its issue time is bound by issuing (the main thread), one well above
   * it by the GPU.
   */
  gpuIssue: Record<string, number> | null;
  /** Timer queries the frame's GPU passes took. */
  gpuSpans: number;
  /** The frame's JS↔WASM boundary crossings (#1256); zero when the module was not instantiated counted. */
  wasm: WasmBoundary;
};

/**
 * Crossings of the JS↔WASM boundary (#1256): calls into the module's exports, calls from the module into its JS imports
 * (each a JS value built or read for Rust: materialization), and the bytes the generated bindings copied in (allocated
 * with `__wbindgen_malloc`/`__wbindgen_realloc`) and out (released with `__wbindgen_free` after the copy).
 */
export type WasmBoundary = { calls: number; imports: number; bytesIn: number; bytesOut: number };

/** Running totals since the counted module was instantiated, and the calls per export. */
const boundary: WasmBoundary & { counted: boolean; byExport: Map<string, { calls: number }> } = {
  counted: false, calls: 0, imports: 0, bytesIn: 0, bytesOut: 0, byExport: new Map(),
};

/** `exports` with each function counting its calls (and the bindings' allocations as bytes copied). */
function countedExports(exports: WebAssembly.Exports): WebAssembly.Exports {
  const counted: WebAssembly.Exports = {};
  for (const [name, value] of Object.entries(exports)) {
    if (typeof value !== "function") { counted[name] = value; continue; }
    const entry = { calls: 0 };
    boundary.byExport.set(name, entry);
    const call = value as (...args: number[]) => unknown;
    counted[name] = name === "__wbindgen_malloc" ? (...args: number[]) => { boundary.calls++; entry.calls++; boundary.bytesIn += args[0] ?? 0; return call(...args); }
      : name === "__wbindgen_realloc" ? (...args: number[]) => { boundary.calls++; entry.calls++; boundary.bytesIn += Math.max(0, (args[2] ?? 0) - (args[1] ?? 0)); return call(...args); }
        : name === "__wbindgen_free" ? (...args: number[]) => { boundary.calls++; entry.calls++; boundary.bytesOut += args[1] ?? 0; return call(...args); }
          : (...args: number[]) => { boundary.calls++; entry.calls++; return call(...args); };
  }
  return counted;
}

/** `imports` with each function counting the module's calls into JS. */
function countedImports(imports: WebAssembly.Imports | undefined): WebAssembly.Imports | undefined {
  if (!imports) { return imports; }
  const counted: WebAssembly.Imports = {};
  for (const [module, functions] of Object.entries(imports)) {
    const wrapped: Record<string, WebAssembly.ImportValue> = {};
    for (const [name, value] of Object.entries(functions)) {
      const call = value as (...args: unknown[]) => unknown;
      wrapped[name] = typeof value === "function" ? (...args: unknown[]) => { boundary.imports++; return call(...args); } : value;
    }
    counted[module] = wrapped;
  }
  return counted;
}

/**
 * Runs `init` (the generated bindings' initialization) with its one `WebAssembly.instantiate` counted (#1256): the
 * instance's exports and imports are wrapped so each frame reports its boundary crossings. Only under `?profile`;
 * the wrappers change no arguments or results.
 */
export async function countWasmBoundary<T>(init: () => Promise<T>): Promise<T> {
  const instantiate = WebAssembly.instantiate;
  const counting = async (module: WebAssembly.Module, imports?: WebAssembly.Imports): Promise<WebAssembly.WebAssemblyInstantiatedSource> => {
    WebAssembly.instantiate = instantiate;
    const instance = await instantiate(module, countedImports(imports));
    boundary.counted = true;
    // Not a `WebAssembly.Instance`, so the bindings take it as an instantiated source.
    return { instance: { exports: countedExports(instance.exports) } as WebAssembly.Instance, module };
  };
  // The bindings pass a compiled module (`loadWasm`), so only that overload is replaced.
  WebAssembly.instantiate = counting as unknown as typeof WebAssembly.instantiate;
  try {
    return await init();
  } finally {
    WebAssembly.instantiate = instantiate;
  }
}

/** One timer query of a frame: its label, and the main-thread time it was open. */
type Span = { label: string; query: WebGLQuery; cpu: number };

/** The GPU label of the time between passes: target switches and clears, and the GPU waiting for the next pass. */
const BETWEEN_PASSES = "between-passes";

/**
 * GPU time per render pass (#1106), from `EXT_disjoint_timer_query_webgl2`. Timer queries cannot nest, so a frame's
 * passes are one chain of back-to-back spans, each one query: a draw with a different label than the open span ends
 * it and starts the next, and the time between two passes (from the end of one `renderer.render` to the first draw of
 * the next) is a span of its own (`BETWEEN_PASSES`). The labels' sum is the GPU time of `Lighting.render`, including
 * any time the GPU waited for the main thread to issue the commands (`gpuIssue`). Results arrive a few frames later;
 * until then the frame's `gpu` is `"pending"`.
 */
class GpuPassTimer {
  readonly #gl: WebGL2RenderingContext;
  readonly #timeElapsed: number;
  readonly #disjoint: number;
  readonly #free: WebGLQuery[] = [];
  readonly #pending: { frame: ProfiledFrame; spans: Span[] }[] = [];
  #spans: Span[] = [];
  #open: { label: string; query: WebGLQuery; start: number } | null = null;

  constructor(gl: WebGL2RenderingContext, ext: { TIME_ELAPSED_EXT: number; GPU_DISJOINT_EXT: number }) {
    this.#gl = gl;
    this.#timeElapsed = ext.TIME_ELAPSED_EXT;
    this.#disjoint = ext.GPU_DISJOINT_EXT;
  }

  /** Starts a frame's chain, between passes. */
  start(): void {
    this.#spans = [];
    this.#open = this.#begin(BETWEEN_PASSES);
  }

  /** The GPU work from here on is `label`'s. */
  enter(label: string): void {
    const open = this.#open;
    if (!open || open.label === label) { return; }
    this.#end();
    this.#open = this.#begin(label);
  }

  /** A pass ended: the GPU work until the next pass draws is between passes. */
  between(): void {
    this.enter(BETWEEN_PASSES);
  }

  /** Ends the chain; `frame.gpu` is filled once every span's result is available. */
  finish(frame: ProfiledFrame): void {
    if (!this.#open) { return; }
    this.#end();
    frame.gpu = "pending";
    frame.gpuSpans = this.#spans.length;
    this.#pending.push({ frame, spans: this.#spans });
    this.#spans = [];
  }

  /** Resolves the frames whose spans have all finished, in order. */
  poll(): void {
    const gl = this.#gl;
    for (let next = this.#pending[0]; next; next = this.#pending[0]) {
      const { frame, spans } = next;
      const last = spans[spans.length - 1]?.query;
      if (last && !gl.getQueryParameter(last, gl.QUERY_RESULT_AVAILABLE)) { return; }
      this.#pending.shift();
      // A disjoint operation (a clock change, a context loss) voids every result still in flight.
      const disjoint = Boolean(gl.getParameter(this.#disjoint));
      const gpu: Record<string, number> = {};
      const issue: Record<string, number> = {};
      for (const { label, query, cpu } of spans) {
        if (!disjoint) { gpu[label] = (gpu[label] ?? 0) + (gl.getQueryParameter(query, gl.QUERY_RESULT) as number) / 1e6; }
        issue[label] = (issue[label] ?? 0) + cpu;
        this.#free.push(query);
      }
      frame.gpu = disjoint ? "disjoint" : gpu;
      frame.gpuIssue = issue;
    }
  }

  #begin(label: string): { label: string; query: WebGLQuery; start: number } {
    const query = this.#free.pop() ?? this.#gl.createQuery();
    this.#gl.beginQuery(this.#timeElapsed, query);
    return { label, query, start: performance.now() };
  }

  #end(): void {
    const open = this.#open;
    if (!open) { return; }
    this.#gl.endQuery(this.#timeElapsed);
    this.#spans.push({ label: open.label, query: open.query, cpu: performance.now() - open.start });
    this.#open = null;
  }
}

const CAPACITY = 36_000;
const ZONE_ADVANCE_MEASURE = "runtime-profiler:js-to-wasm:zone-advance";

class FrameProfile {
  readonly #frames: ProfiledFrame[] = [];
  #current: ProfiledFrame | null = null;
  #last = 0;
  /** The GPU pass timer, once a lit frame looked for it; `null` without the timer-query extension. */
  #gpu: GpuPassTimer | null | undefined;
  /** The boundary totals when the current frame began. */
  #crossed: WasmBoundary = { calls: 0, imports: 0, bytesIn: 0, bytesOut: 0 };

  begin(raf: number): void {
    this.#gpu?.poll();
    const start = performance.now();
    this.#last = start;
    this.#crossed = { calls: boundary.calls, imports: boundary.imports, bytesIn: boundary.bytesIn, bytesOut: boundary.bytesOut };
    this.#current = {
      raf, start, end: start, passes: [], mainDraws: [], shadowDraws: [], ticks: 0, viewer: [0, 0], heading: 0, nodes: 0, instanceBatches: 0,
      created: { objects: 0, geometries: 0, materials: 0, instanceUploads: 0 },
      phases: { input: 0, simulation: 0, projection: 0, units: 0, scene: 0, render: 0, hud: 0 },
      gpu: null, gpuIssue: null, gpuSpans: 0, wasm: { calls: 0, imports: 0, bytesIn: 0, bytesOut: 0 },
    };
  }

  /** The current frame's GPU pass timer for `renderer`'s context, or null when the frame is not profiled or untimed. */
  gpuTimer(renderer: THREE.WebGLRenderer): GpuPassTimer | null {
    if (!this.#current) { return null; }
    if (this.#gpu === undefined) {
      const gl = renderer.getContext();
      const ext = gl instanceof WebGL2RenderingContext ? gl.getExtension("EXT_disjoint_timer_query_webgl2") : null;
      this.#gpu = ext ? new GpuPassTimer(gl as WebGL2RenderingContext, ext) : null;
    }
    return this.#gpu;
  }

  /** Whether GPU pass times are measured: null until a lit frame looked for the timer-query extension. */
  gpuSupported(): boolean | null {
    return this.#gpu === undefined ? null : this.#gpu !== null;
  }

  /** The current frame, for the GPU pass timer to fill in once its results arrive. */
  current(): ProfiledFrame | null {
    return this.#current;
  }

  /** Charges the time since the previous phase boundary to `phase`. */
  phase(phase: FramePhase): void {
    const current = this.#current;
    if (!current) { return; }
    const now = performance.now();
    current.phases[phase] += now - this.#last;
    if (phase === "simulation") {
      performance.measure(ZONE_ADVANCE_MEASURE, { start: this.#last, end: now });
      performance.clearMeasures(ZONE_ADVANCE_MEASURE);
    }
    this.#last = now;
  }

  facts(facts: FrameFacts): void {
    if (this.#current) { Object.assign(this.#current, facts); }
  }

  draws(passes: PassDraws[], mainDraws: DrawContributor[], shadowDraws: DrawContributor[]): void {
    if (this.#current) { Object.assign(this.#current, { passes, mainDraws, shadowDraws }); }
  }

  /** Ends a world frame; the remainder since the last boundary is HUD work. Selection frames are dropped. */
  end(): void {
    const current = this.#current;
    if (!current) { return; }
    this.phase("hud");
    this.#current = null;
    if (current.nodes === 0) { return; }
    current.end = this.#last;
    const crossed = this.#crossed;
    current.wasm = { calls: boundary.calls - crossed.calls, imports: boundary.imports - crossed.imports,
      bytesIn: boundary.bytesIn - crossed.bytesIn, bytesOut: boundary.bytesOut - crossed.bytesOut };
    if (this.#frames.length >= CAPACITY) { this.#frames.shift(); }
    this.#frames.push(current);
  }

  /** The recorded frames, up to the first whose GPU times are still in flight (they follow in a later take). */
  take(): ProfiledFrame[] {
    this.#gpu?.poll();
    const pending = this.#frames.findIndex((frame) => frame.gpu === "pending");
    return this.#frames.splice(0, pending < 0 ? this.#frames.length : pending);
  }
}

let active: FrameProfile | null = null;

/** Whether the module's boundary is counted, and each export's calls since, most first (#1256). */
export type WasmBoundaryTotals = { counted: boolean; exports: { name: string; calls: number }[] };

/** Turns profiling on for this page and returns the reader the harness uses. */
export function enableFrameProfile(): { take(): ProfiledFrame[]; gpuSupported(): boolean | null; wasmBoundary(): WasmBoundaryTotals } {
  active ??= new FrameProfile();
  const profile = active;
  return {
    take: () => profile.take(),
    gpuSupported: () => profile.gpuSupported(),
    wasmBoundary: () => ({
      counted: boundary.counted,
      exports: [...boundary.byExport].map(([name, { calls }]) => ({ name, calls })).filter(({ calls }) => calls > 0).sort((a, b) => b.calls - a.calls),
    }),
  };
}

/** Whether `?profile` is on; guard any per-frame allocation for the profile with it. */
export function profiling(): boolean { return active !== null; }
export function profileBegin(raf: number): void { active?.begin(raf); }
export function profilePhase(phase: FramePhase): void { active?.phase(phase); }
export function profileFacts(facts: FrameFacts): void { active?.facts(facts); }
export function profileEnd(): void { active?.end(); }

/**
 * A drawn object's labels (#1113): its contributor key in the main pass and in a shadow view, and its draw kind, each
 * computed once for the geometry, material and parent it was drawn with. Building them per draw (a walk up the tree, a
 * string and a regular expression each) was about a tenth of the profiled frame's render phase.
 */
type DrawLabels = {
  parent: THREE.Object3D | null;
  main: { geometry: THREE.BufferGeometry; material: THREE.Material; key: string } | null;
  shadow: { geometry: THREE.BufferGeometry; key: string } | null;
  kind: { material: THREE.Material; kind: string } | null;
};
const drawLabels = new WeakMap<THREE.Object3D, DrawLabels>();

function labelsOf(object: THREE.Object3D): DrawLabels {
  let labels = drawLabels.get(object);
  if (!labels || labels.parent !== object.parent) {
    labels = { parent: object.parent, main: null, shadow: null, kind: null };
    drawLabels.set(object, labels);
  }
  return labels;
}

/** `contributor`, cached per object. */
function contributorKey(object: THREE.Object3D, geometry: THREE.BufferGeometry, material: THREE.Material | null): string {
  const labels = labelsOf(object);
  if (material) {
    const main = labels.main;
    if (main?.geometry === geometry && main.material === material) { return main.key; }
    labels.main = { geometry, material, key: contributor(object, geometry, material) };
    return labels.main.key;
  }
  if (labels.shadow?.geometry === geometry) { return labels.shadow.key; }
  labels.shadow = { geometry, key: contributor(object, geometry, null) };
  return labels.shadow.key;
}

/** The GPU label of a main-pass draw: `pass:kind`, its kind cached per object and the label per pass and kind. */
const passLabels = new Map<string, Map<string, string>>();
function mainDrawLabel(pass: string, object: THREE.Object3D, material: THREE.Material): string {
  const labels = labelsOf(object);
  let kind = labels.kind?.material === material ? labels.kind.kind : null;
  if (kind === null) {
    kind = drawKind(object, material);
    labels.kind = { material, kind };
  }
  let byKind = passLabels.get(pass);
  if (!byKind) { passLabels.set(pass, byKind = new Map()); }
  let label = byKind.get(kind);
  if (label === undefined) { byKind.set(kind, label = `${pass}:${kind}`); }
  return label;
}

/**
 * A drawn object's contributor key: the scene child it hangs under, its nearest name (digits folded, so units group, or
 * its geometry when nothing up the tree is named) and, in the main pass, its material (shadow passes draw with the
 * shadow material).
 */
function contributor(object: THREE.Object3D, geometry: THREE.BufferGeometry, material: THREE.Material | null): string {
  let named: THREE.Object3D | null = object;
  while (named && !named.name) { named = named.parent; }
  let root = object;
  while (root.parent && !(root.parent as THREE.Scene).isScene) { root = root.parent; }
  const name = named?.name ?? `${object.type}:${geometry.name || geometry.type}`;
  const under = root !== object && root !== named ? `${root.name || root.type} › ` : "";
  const instanced = (object as THREE.InstancedMesh).isInstancedMesh ? " [instanced]" : "";
  return `${under}${name}`.replace(/\d+/g, "#") + `${material ? ` | ${material.name || material.type}` : ""}${instanced}`;
}

/**
 * What a main-pass draw is, for its GPU time (#1106), from the scene child it hangs under: grass, terrain, the batched
 * static scene, water (rivers and lakes), units, nature (trees and bushes: its alpha-masked leaves apart from the rest,
 * #1114), ground detail, other kits, or other.
 */
function drawKind(object: THREE.Object3D, material: THREE.Material): string {
  let root = object;
  while (root.parent && !(root.parent as THREE.Scene).isScene) { root = root.parent; }
  const name = root.name;
  switch (name) {
    case "greyhaven.grass": return "grass";
    case "greyhaven.terrain": return "terrain";
    case "static-scene": return "static-scene";
    case "greyhaven.nature": return (material as { alphaMode?: string }).alphaMode === "mask" ? "nature-leaves" : !material.colorWrite ? "nature-depth" : "nature";
  }
  if (/^river-|water|lake/i.test(name)) { return "water"; }
  if (name.startsWith("unit-")) { return "units"; }
  if (/^scenery\..*\.detail$/.test(name)) { return "ground-detail"; }
  if (name.endsWith(".kit") || name.startsWith("greyhaven.")) { return "kits"; }
  return "other";
}

/**
 * The pass of a render of anything but the scene (a fullscreen quad): the sky's LUTs before the main pass, its
 * composite between the opaque and blended main draws, then tone mapping (reads the HDR frame) and the output pass.
 */
function quadPass(drawn: THREE.Object3D, mainDone: boolean, mainStarted: boolean): string {
  if (!mainStarted) { return "sky"; }
  if (!mainDone) { return "sky-composite"; }
  const uniforms = ((drawn as THREE.Mesh).material as THREE.ShaderMaterial | undefined)?.uniforms ?? {};
  return "hdrTexture" in uniforms ? "tone-mapping" : "postTexture" in uniforms ? "output" : "post";
}

/**
 * Which of the sky's passes a quad draws, for its GPU label: the aerial-perspective march (its 32 slices, several a pass),
 * the environment cube and its filters, or otherwise its target's size (256x128 transmittance, 32x32 multiple
 * scattering, 400x200 sky view in three-lighting's atmosphere).
 */
function skyLut(drawn: THREE.Object3D, target: THREE.WebGLRenderTarget | null): string {
  const uniforms = ((drawn as THREE.Mesh).material as THREE.ShaderMaterial | undefined)?.uniforms ?? {};
  if ("throughputIn" in uniforms) { return "aerial-march"; }
  if ("face" in uniforms) { return "environment"; }
  return target ? `${target.width}x${target.height}` : "canvas";
}

/**
 * Runs `draw` (the lighting's passes) counting each `renderer.render` of `scene` as a pass: an orthographic camera is a
 * sun cascade, `camera` the main pass (opaque, then transparent when the sky splits it), any other camera a local
 * shadow view; renders of other scenes are the sky's LUTs, its composite, tone mapping and output (`quadPass`). The
 * main and shadow passes' draws are grouped by contributor. With `EXT_disjoint_timer_query_webgl2` each pass's GPU
 * time is measured too (`GpuPassTimer`), the main passes' by what draws (`drawKind`). Only three's counters and timer
 * queries are read: what is drawn does not change.
 */
export function profileRenderPasses(renderer: THREE.WebGLRenderer, scene: THREE.Scene, camera: THREE.Camera, split: boolean, draw: () => void): void {
  const profile = active;
  if (!profile) { draw(); return; }
  const info = renderer.info;
  const timer = profile.gpuTimer(renderer);
  const frame = profile.current();
  const passes: PassDraws[] = [];
  const contributors = { main: new Map<string, DrawContributor>(), shadow: new Map<string, DrawContributor>() };
  let mains = 0;
  const mainsInFrame = split ? 2 : 1;
  let grouped: Map<string, DrawContributor> | null = null;
  // The main pass a draw belongs to, for its GPU label, and the pass drawing (for its MSAA resolve).
  let mainPass: string | null = null;
  let drawing = "";
  const render = renderer.render;
  const direct = renderer.renderBufferDirect;
  const gl = renderer.getContext() as WebGL2RenderingContext;
  const blit = gl.blitFramebuffer;
  renderer.render = function profiledRender(this: THREE.WebGLRenderer, drawn: THREE.Object3D, view: THREE.Camera): void {
    const isMain = drawn === scene && view === camera;
    const pass = drawn !== scene ? quadPass(drawn, mains >= mainsInFrame, mains > 0)
      : (view as THREE.OrthographicCamera).isOrthographicCamera ? `sun-cascade-${sunCascade(scene, this.getRenderTarget())}`
        : isMain ? (split ? (mains === 0 ? "main-opaque" : "main-transparent") : "main")
          : "local-shadows";
    if (isMain) { mains++; }
    const calls = info.autoReset ? 0 : info.render.calls;
    const triangles = info.autoReset ? 0 : info.render.triangles;
    grouped = drawn !== scene ? null : isMain ? contributors.main : contributors.shadow;
    mainPass = isMain ? pass : null;
    drawing = pass;
    // A main pass's draws label themselves (`renderBufferDirect`).
    if (!isMain) { timer?.enter(pass === "sky" ? `sky:${skyLut(drawn, this.getRenderTarget())}` : pass); }
    try {
      render.call(this, drawn, view);
    } finally {
      grouped = null;
      mainPass = null;
      timer?.between();
    }
    const counted = { pass, calls: info.render.calls - calls, triangles: info.render.triangles - triangles };
    const last = passes[passes.length - 1];
    if (last?.pass === pass) { last.calls += counted.calls; last.triangles += counted.triangles; } else { passes.push(counted); }
  };
  renderer.renderBufferDirect = function profiledDraw(this: THREE.WebGLRenderer, view, drawnScene, geometry, material, object, group): void {
    if (mainPass !== null && timer) { timer.enter(mainDrawLabel(mainPass, object, material)); }
    const into = grouped;
    if (!into) { direct.call(this, view, drawnScene, geometry, material, object, group); return; }
    const calls = info.render.calls;
    const triangles = info.render.triangles;
    direct.call(this, view, drawnScene, geometry, material, object, group);
    const key = contributorKey(object, geometry, into === contributors.main ? material : null);
    const entry = into.get(key) ?? { key, calls: 0, triangles: 0 };
    entry.calls += info.render.calls - calls;
    entry.triangles += info.render.triangles - triangles;
    into.set(key, entry);
  };
  if (timer) {
    // three resolves a multisampled target (the HDR frame) with a blit at the end of the render that drew into it.
    gl.blitFramebuffer = function profiledBlit(this: WebGL2RenderingContext, ...args: Parameters<WebGL2RenderingContext["blitFramebuffer"]>): void {
      timer.enter(`${drawing}:resolve`);
      blit.apply(this, args);
    };
    timer.start();
  }
  try {
    draw();
  } finally {
    renderer.render = render;
    renderer.renderBufferDirect = direct;
    if (timer) { delete (gl as Partial<WebGL2RenderingContext>).blitFramebuffer; }
    if (timer && frame) { timer.finish(frame); }
  }
  profile.draws(passes, [...contributors.main.values()], [...contributors.shadow.values()]);
}

/**
 * Each scene's sun cascade shadow maps, numbered in the order first drawn (its lighting draws them all, nearest first,
 * at first).
 */
const cascadeTargets = new WeakMap<THREE.Scene, { indices: WeakMap<object, number>; count: number }>();

/**
 * A sun cascade's index by its shadow map, so a cascade keeps its name when staggered cascades (#1083) skip the
 * others in a frame.
 */
function sunCascade(scene: THREE.Scene, target: THREE.WebGLRenderTarget | null): number | string {
  if (!target) { return "?"; }
  let numbered = cascadeTargets.get(scene);
  if (!numbered) {
    numbered = { indices: new WeakMap(), count: 0 };
    cascadeTargets.set(scene, numbered);
  }
  let index = numbered.indices.get(target);
  if (index === undefined) {
    index = numbered.count++;
    numbered.indices.set(target, index);
  }
  return index;
}
