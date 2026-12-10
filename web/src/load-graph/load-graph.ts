import { wasm } from "../wasm";

/**
 * The browser's load graph (#1810, ADR 0024): the shared Rust plan and tracker
 * (`mmorpg_presentation::load_graph`, through `mmorpg-wasm`'s `LoadGraph`) fed by the page's
 * existing loaders. Recording only appends to a log here: no Wasm call, fetch or await happens
 * on a loader's path, so what loads when is unchanged. The log is applied to the Wasm graph
 * when the overlay or `loadingReport()` asks, and replayed into a new graph if the drawing
 * backend turns out to be the other one.
 */
export type LoadState = "queued" | "fetching" | "decoded" | "uploaded" | "warmed" | "failed";
export type LoadPhase = "boot" | "title" | "picker" | "creator" | "entering" | "world";
export type LoadClient = "webgl2" | "webgpu";

type Entry =
  | { kind: "report"; id: string; state: LoadState; at: number; bytes: number }
  | { kind: "phase"; phase: LoadPhase; at: number }
  | { kind: "select"; viewer: readonly string[]; spawn: number | null }
  | { kind: "closures"; directory: string; index: string }
  | { kind: "attach" }
  | { kind: "first"; at: number };

/** The overlay's view of the graph (`LoadTracker::summary`). */
export type LoadSummary = {
  client: string;
  phase: LoadPhase;
  phases: [LoadPhase, number][];
  tiers: { tier: string; name: string; nodes: number; done: number; failed: number; active: number; bytes: number; spanMs: number; completedIn: LoadPhase | null; states: string }[];
  pending: string[];
  findings: string[];
  firstFrame: { enterMs: number | null; atMs: number; blockers: { id: string; tier: string | null; ms: number; planned: boolean }[]; entryMissing: string[] } | null;
  timeline: { id: string; tier: string | null; startMs: number; endMs: number | null; state: LoadState }[];
  work: { reports: number; summaryVisits: number; eventsKept: number; eventsDropped: number };
};

/** How many log entries the page keeps; later reports are counted only. */
const LOG_CAPACITY = 60_000;

/**
 * The pipeline family a three.js program draws with (#1812): skinned or batched by the defines three put in its vertex
 * shader (`USE_SKINNING`; `USE_BATCHING` or `USE_INSTANCING`), else the grass, water or terrain by its name, else static.
 * Without the shader's source, by its name alone.
 */
export function programFamily(name: string, vertexSource: string | null = null): string {
  if (vertexSource?.includes("#define USE_SKINNING")) { return "skinned"; }
  if (vertexSource?.includes("#define USE_BATCHING") || vertexSource?.includes("#define USE_INSTANCING")) { return "batched"; }
  const lower = name.toLowerCase();
  if (lower.includes("skin")) { return "skinned"; }
  if (lower.includes("batch")) { return "batched"; }
  if (lower.includes("grass")) { return "grass"; }
  if (lower.includes("water")) { return "water"; }
  if (lower.includes("terrain") || lower.includes("ground")) { return "terrain"; }
  return "static";
}

/** A three.js program as `renderer.info.programs` lists it. */
export type ProgramInfo = { name?: string; vertexShader?: WebGLShader };

/** One program as it was created: its family, name, when and in which phase (#1812). */
export type ProgramRecord = { family: string; name: string; at: number; phase: LoadPhase; features: readonly string[] };

/** How many created programs the page keeps for the export. */
const PROGRAM_CAPACITY = 4_096;

/** The site path of a same-origin resource URL below the page's base, or null. */
export function sitePath(url: string, base = `${location.origin}${import.meta.env.BASE_URL}`): string | null {
  if (!url.startsWith(base)) { return null; }
  const path = url.slice(base.length).split(/[?#]/, 1)[0] ?? "";
  return path === "" ? null : decodeURIComponent(path);
}

export class LoadGraphLog {
  readonly #log: Entry[] = [];
  #dropped = 0;
  #client: LoadClient = "webgl2";
  #graph: InstanceType<typeof wasm.LoadGraph> | null = null;
  #applied = 0;
  #phase: LoadPhase = "boot";
  #selection = "";
  #lastProgram: ProgramInfo | null = null;
  readonly #seenPrograms = new WeakSet<ProgramInfo>();
  readonly #programLog: ProgramRecord[] = [];
  #observer: PerformanceObserver | null = null;

  #push(entry: Entry): void {
    if (this.#log.length < LOG_CAPACITY) { this.#log.push(entry); } else { this.#dropped += 1; }
  }

  /** Node `id` reached `state` now (or at `at`, page milliseconds), with `bytes` more fetched for it. */
  report(id: string, state: LoadState, bytes = 0, at = performance.now()): void {
    this.#push({ kind: "report", id, state, at, bytes });
  }

  /** Enters `phase` now; repeating the current phase records nothing. */
  phase(phase: LoadPhase, at = performance.now()): void {
    if (phase === this.#phase) { return; }
    this.#phase = phase;
    this.#push({ kind: "phase", phase, at });
  }

  get currentPhase(): LoadPhase { return this.#phase; }

  /** The selected look's entries (`<key>.<variant>`) and its spawn area; records only a change. */
  select(viewer: readonly string[], spawn: number | null): void {
    const key = `${viewer.join(",")}|${spawn ?? ""}`;
    if (key === this.#selection) { return; }
    this.#selection = key;
    this.#push({ kind: "select", viewer: [...viewer], spawn });
  }

  /** A bundle's download index (its site directory and parsed JSON) for the plan's file closures. */
  closures(directory: string, index: unknown): void {
    this.#push({ kind: "closures", directory, index: JSON.stringify(index) });
  }

  /** The zone's scenery is built: the plan lists its areas from now on. */
  attachZone(): void { this.#push({ kind: "attach" }); }

  /** The first world frame was drawn now. */
  firstWorldFrame(at = performance.now()): void { this.#push({ kind: "first", at }); }

  /** Which backend draws: a change replays the log into a graph for it. */
  setClient(client: LoadClient): void {
    if (client === this.#client) { return; }
    this.#client = client;
    this.#graph?.free();
    this.#graph = null;
    this.#applied = 0;
  }

  /**
   * Each three.js program created since the last call, as a warm of its family's pipeline, and kept for the export with
   * its phase (#1812): `programs` is the renderer's `info.programs`, which appends new programs and drops released
   * ones; `gl` reads each new program's vertex shader for its defines. A list whose last program is unchanged costs one
   * comparison; otherwise only the programs not seen before are walked, from the end.
   */
  programs(programs: readonly ProgramInfo[] | undefined, gl: WebGL2RenderingContext | null = null): void {
    const last = programs?.at(-1);
    if (!programs || last === undefined || last === this.#lastProgram) { return; }
    this.#lastProgram = last;
    const fresh: ProgramInfo[] = [];
    for (let index = programs.length - 1; index >= 0; index -= 1) {
      const program = programs[index]!;
      if (this.#seenPrograms.has(program)) { break; }
      this.#seenPrograms.add(program);
      fresh.push(program);
    }
    const at = performance.now();
    for (const program of fresh.reverse()) {
      const source = gl && program.vertexShader ? gl.getShaderSource(program.vertexShader) : null;
      const name = program.name ?? "";
      const family = programFamily(name, source);
      this.report(`pipeline:${family}`, "warmed", 0, at);
      if (this.#programLog.length < PROGRAM_CAPACITY) {
        // The `USE_*` features three defined for it: what tells a late program's variant apart.
        const features = source ? [...source.matchAll(/^#define (USE_\w+)/gm)].map((match) => match[1]!) : [];
        this.#programLog.push({ family, name, at, phase: this.#phase, features });
      }
    }
  }

  /** The programs created so far, in order (#1812). */
  get programLog(): readonly ProgramRecord[] { return this.#programLog; }

  /**
   * Observes every same-origin resource the page fetches as a file node: fetching at its start, decoded (bytes at
   * hand) at its response end, with its encoded size. Resource timing is reported by the browser after the fact, so
   * the loaders themselves are untouched.
   */
  observeResources(): void {
    if (this.#observer || typeof PerformanceObserver === "undefined") { return; }
    const take = (entries: PerformanceEntryList) => {
      for (const entry of entries as PerformanceResourceTiming[]) {
        const path = sitePath(entry.name);
        if (path === null) { continue; }
        const id = `file:${path}`;
        this.report(id, "fetching", 0, entry.startTime);
        const bytes = entry.encodedBodySize || entry.transferSize || entry.decodedBodySize || 0;
        this.report(id, entry.responseStatus >= 400 ? "failed" : "decoded", bytes, entry.responseEnd);
      }
    };
    try {
      this.#observer = new PerformanceObserver((list) => take(list.getEntries()));
      this.#observer.observe({ type: "resource", buffered: true });
    } catch {
      this.#observer = null;
    }
  }

  /** The Wasm graph with the whole log applied, or null before the module loaded. */
  #applyLog(): InstanceType<typeof wasm.LoadGraph> | null {
    if (!this.#graph) {
      try {
        this.#graph = new wasm.LoadGraph(this.#client);
      } catch {
        return null;
      }
      this.#applied = 0;
    }
    const graph = this.#graph;
    for (; this.#applied < this.#log.length; this.#applied += 1) {
      const entry = this.#log[this.#applied]!;
      switch (entry.kind) {
        case "report": graph.report(entry.id, entry.state, entry.at, entry.bytes); break;
        case "phase": graph.phase(entry.phase, entry.at); break;
        case "select": graph.select([...entry.viewer], entry.spawn ?? undefined); break;
        case "closures": graph.addClosures(entry.directory, entry.index); break;
        case "attach": graph.attachZone(); break;
        case "first": graph.firstWorldFrame(entry.at); break;
      }
    }
    return graph;
  }

  /** The overlay's summary, or null before the Wasm module loaded. */
  summary(): LoadSummary | null {
    const graph = this.#applyLog();
    return graph ? JSON.parse(graph.summary()) as LoadSummary : null;
  }

  /** The whole graph as JSON (`loadingReport().loadGraph`), or null before the Wasm module loaded. */
  exportReport(): unknown {
    const graph = this.#applyLog();
    if (!graph) { return null; }
    const report = JSON.parse(graph.reportJson()) as Record<string, unknown>;
    return { ...report, logged: this.#log.length, logDropped: this.#dropped, programs: programSummary(this.#programLog), programLog: this.#programLog };
  }
}

/** The page's one load graph. */
export const loadGraph = new LoadGraphLog();

/** Programs created per phase and family (#1812): those after `picker` are the ones the entry compiled late. */
export function programSummary(records: readonly ProgramRecord[]): Record<string, Record<string, number>> {
  const summary: Record<string, Record<string, number>> = {};
  for (const { phase, family } of records) {
    const families = (summary[phase] ??= {});
    families[family] = (families[family] ?? 0) + 1;
  }
  return summary;
}
