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

/** A pipeline family a three.js program draws with, by its name (`[skin]`, `[batch]`, #1806). */
export function programFamily(name: string): string {
  const lower = name.toLowerCase();
  if (lower.includes("skin")) { return "skinned"; }
  if (lower.includes("batch")) { return "batched"; }
  if (lower.includes("grass")) { return "grass"; }
  if (lower.includes("water")) { return "water"; }
  if (lower.includes("terrain") || lower.includes("ground")) { return "terrain"; }
  return "static";
}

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
  #programs = 0;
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
   * Each three.js program compiled since the last call, as a warm of its family's pipeline: `programs` is the
   * renderer's `info.programs`. Only a grown list is walked.
   */
  programs(programs: readonly { name?: string }[] | undefined): void {
    if (!programs || programs.length <= this.#programs) { return; }
    const at = performance.now();
    for (let index = this.#programs; index < programs.length; index += 1) {
      this.report(`pipeline:${programFamily(programs[index]?.name ?? "")}`, "warmed", 0, at);
    }
    this.#programs = programs.length;
  }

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
    return { ...report, logged: this.#log.length, logDropped: this.#dropped };
  }
}

/** The page's one load graph. */
export const loadGraph = new LoadGraphLog();
