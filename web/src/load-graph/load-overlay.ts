import { loadGraph, type LoadSummary } from "./load-graph";

/**
 * The load graph overlay (#1810): `?loading` shows it, F2 toggles it and Shift+F2 saves the JSON export. Per tier
 * the nodes coloured by state with their totals, the loads still pending, the unplanned loads the plan claims to
 * cover (its findings), what the first world frame waited for, and a timeline of the longest loads. It reads the
 * graph at most four times a second while shown; hidden, it costs one comparison a frame.
 */
const STATE_COLOURS: Record<string, string> = {
  p: "#36404b", q: "#7a74b8", f: "#e0a43a", d: "#5aa0d8", u: "#7fd6c4", w: "#62cf6c", x: "#e2534b",
};
const STATE_NAMES: Record<string, string> = {
  p: "planned", q: "queued", f: "fetching", d: "decoded", u: "uploaded", w: "warmed", x: "failed",
};
const TIER_COLOURS = ["#f2c14e", "#62cf6c", "#5aa0d8", "#a58ae0", "#8c97a3"];
const CELL = 4;
const WIDTH = 380;

function megabytes(bytes: number): string {
  return bytes >= 1_048_576 ? `${(bytes / 1_048_576).toFixed(1)} MB` : `${Math.round(bytes / 1024)} kB`;
}

function element<K extends keyof HTMLElementTagNameMap>(tag: K, text?: string, className?: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (text !== undefined) { node.textContent = text; }
  if (className) { node.className = className; }
  return node;
}

/** A canvas of one cell per node, coloured by its state letter. */
function stateGrid(states: string): HTMLCanvasElement {
  const columns = Math.floor(WIDTH / CELL);
  const canvas = element("canvas");
  canvas.width = WIDTH;
  canvas.height = Math.max(1, Math.ceil(states.length / columns)) * CELL;
  const context = canvas.getContext("2d");
  if (context) {
    for (let index = 0; index < states.length; index += 1) {
      context.fillStyle = STATE_COLOURS[states[index]!] ?? "#000";
      context.fillRect((index % columns) * CELL, Math.floor(index / columns) * CELL, CELL - 1, CELL - 1);
    }
  }
  return canvas;
}

/** The longest loads as bars over time, coloured by tier, with the phase changes as lines. */
function timeline(summary: LoadSummary): HTMLCanvasElement {
  const spans = summary.timeline;
  const rows = Math.max(spans.length, 1);
  const canvas = element("canvas");
  canvas.width = WIDTH;
  canvas.height = rows * 5 + 14;
  const context = canvas.getContext("2d");
  if (!context) { return canvas; }
  const end = Math.max(1, ...spans.map((span) => span.endMs ?? span.startMs), ...summary.phases.map(([, at]) => at));
  const x = (ms: number) => (ms / end) * (WIDTH - 2);
  spans.forEach((span, row) => {
    const tier = span.tier === null ? 5 : ["Picker", "Entry", "Spawn", "Neighbours", "Rest"].indexOf(span.tier);
    context.fillStyle = span.state === "failed" ? STATE_COLOURS.x! : TIER_COLOURS[tier] ?? "#e2534b";
    const from = x(span.startMs);
    context.fillRect(from, row * 5 + 12, Math.max(1, x(span.endMs ?? end) - from), 4);
  });
  context.font = "9px ui-monospace, monospace";
  for (const [phase, at] of summary.phases) {
    context.fillStyle = "rgb(255 255 255 / 45%)";
    context.fillRect(x(at), 0, 1, canvas.height);
    context.fillText(phase, x(at) + 2, 9);
  }
  return canvas;
}

export class LoadOverlay {
  readonly #element: HTMLElement;
  #shownAt = 0;

  constructor(element: HTMLElement) {
    this.#element = element;
    this.#element.addEventListener("click", (event) => {
      if ((event.target as HTMLElement | null)?.dataset.action === "save") { saveLoadReport(); }
    });
  }

  get visible(): boolean { return !this.#element.hidden; }

  toggle(): void {
    this.#element.hidden = !this.#element.hidden;
    this.#shownAt = 0;
  }

  /** Redraws at most four times a second while shown. */
  update(nowMs: number): void {
    if (this.#element.hidden || nowMs - this.#shownAt < 250) { return; }
    this.#shownAt = nowMs;
    const summary = loadGraph.summary();
    if (!summary) {
      this.#element.replaceChildren(element("p", "Load graph: waiting for the Wasm module…"));
      return;
    }
    this.#element.replaceChildren(...this.#render(summary));
    this.#element.dataset.summary = JSON.stringify({
      phase: summary.phase,
      tiers: summary.tiers.map(({ tier, nodes, done, bytes, spanMs }) => ({ tier, nodes, done, bytes, spanMs })),
      findings: summary.findings.length,
      blockers: summary.firstFrame?.blockers.slice(0, 5) ?? null,
    });
  }

  #render(summary: LoadSummary): HTMLElement[] {
    const parts: HTMLElement[] = [];
    const head = element("header");
    head.append(element("strong", `Load graph · ${summary.client} · ${summary.phase}`), element("button", "Save JSON (Shift+F2)", "load-save"));
    (head.lastChild as HTMLElement).dataset.action = "save";
    parts.push(head);
    const legend = element("p", undefined, "load-legend");
    for (const [letter, name] of Object.entries(STATE_NAMES)) {
      const swatch = element("span", name);
      swatch.style.setProperty("--swatch", STATE_COLOURS[letter]!);
      legend.append(swatch);
    }
    parts.push(legend);
    for (const tier of summary.tiers) {
      const row = element("section", undefined, "load-tier");
      const done = tier.nodes === 0 ? "—" : `${tier.done}/${tier.nodes}`;
      const span = tier.spanMs > 0 ? ` · ${Math.round(tier.spanMs)} ms` : "";
      const completed = tier.completedIn ? ` · done in ${tier.completedIn}` : tier.active ? ` · ${tier.active} active` : "";
      row.append(element("h3", `${tier.tier} ${tier.name}: ${done} · ${megabytes(tier.bytes)}${span}${completed}${tier.failed ? ` · ${tier.failed} failed` : ""}`));
      if (tier.states.length > 0) { row.append(stateGrid(tier.states)); }
      parts.push(row);
    }
    const first = summary.firstFrame;
    if (first) {
      const block = element("section", undefined, "load-list");
      const waited = first.enterMs === null ? "" : ` ${Math.round(first.atMs - first.enterMs)} ms after Enter World`;
      block.append(element("h3", `First world frame${waited}; blocked by`));
      const list = element("ol");
      for (const blocker of first.blockers.slice(0, 10)) {
        list.append(element("li", `${blocker.id} ${Math.round(blocker.ms)} ms${blocker.planned ? "" : " (unplanned)"}`));
      }
      block.append(list);
      if (first.entryMissing.length > 0) {
        block.append(element("p", `T0/T1 not done at the first frame: ${first.entryMissing.length} (${first.entryMissing.slice(0, 4).join(", ")}${first.entryMissing.length > 4 ? ", …" : ""})`));
      }
      parts.push(block);
    }
    for (const [title, ids] of [["Pending", summary.pending], ["Unplanned (findings)", summary.findings]] as const) {
      if (ids.length === 0) { continue; }
      const block = element("section", undefined, "load-list");
      block.append(element("h3", `${title}: ${ids.length}`));
      const list = element("ul");
      for (const id of ids.slice(0, 8)) { list.append(element("li", id)); }
      block.append(list);
      parts.push(block);
    }
    const line = element("section", undefined, "load-list");
    line.append(element("h3", "Timeline (longest loads by tier)"), timeline(summary));
    parts.push(line);
    return parts;
  }
}

/** Saves the load graph's JSON export as a download. */
export function saveLoadReport(): void {
  const report = loadGraph.exportReport();
  if (!report) { return; }
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([JSON.stringify(report, null, 1)], { type: "application/json" }));
  link.download = `load-graph-${loadGraph.currentPhase}.json`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1_000);
}
