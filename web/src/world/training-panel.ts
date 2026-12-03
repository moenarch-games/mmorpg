import type { ProjectionView } from "../replication";
import type { TrainingControl } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { wasm } from "../wasm";

type Lines = ReturnType<typeof wasm.trainingGeometry>;
type Project = (point: number[]) => readonly [number, number] | null;

export class TrainingPanel {
  readonly #root = document.createElement("aside");
  readonly #overlay = document.createElement("canvas");
  readonly #controls = new Map<TrainingControl, HTMLButtonElement>();
  readonly #values = new Map<string, HTMLElement>();
  readonly #log = document.createElement("div");
  readonly #toggle = document.createElement("input");
  readonly #compact = document.createElement("span");
  readonly #body = document.createElement("div");
  #projection: ProjectionView | null = null;
  #lines: Lines | null = null;

  constructor(parent: HTMLElement, send: (control: TrainingControl) => void) {
    this.#root.className = "training-panel";
    this.#root.setAttribute("aria-label", "Training");
    this.#root.hidden = true;
    const heading = document.createElement("button");
    heading.type = "button";
    heading.textContent = "Training";
    heading.setAttribute("aria-expanded", "true");
    heading.append(this.#compact);
    heading.addEventListener("click", () => {
      this.#body.hidden = !this.#body.hidden;
      this.#root.classList.toggle("compact", this.#body.hidden);
      heading.setAttribute("aria-expanded", String(!this.#body.hidden));
    });
    this.#root.append(heading, this.#body);
    const section = (name: string) => {
      const details = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = name;
      details.open = true;
      details.append(summary);
      this.#body.append(details);
      return details;
    };
    const stats = section("Damage & DPS");
    const row = (parent: HTMLElement, label: string, key: string) => {
      const line = document.createElement("div");
      line.className = "training-row";
      const value = document.createElement("strong");
      line.append(label, value);
      parent.append(line);
      this.#values.set(key, value);
    };
    for (const [label, key] of Object.entries({ "DPS · last 5 s": "current", "Average DPS": "average", "Total damage": "total", Elapsed: "elapsed", Hits: "hits", "Critical hits": "critical" })) {
      row(stats, label, key);
    }
    this.#log.className = "training-log";
    this.#log.tabIndex = 0;
    section("Recent attacks").append(this.#log);
    const controls = section("Practice controls");
    this.#toggle.type = "checkbox";
    const label = document.createElement("label");
    label.append(this.#toggle, " Show hitboxes and hurtboxes");
    controls.append(label);
    this.#toggle.addEventListener("change", () => { this.#projection = null; });
    const button = (control: TrainingControl, text: string) => {
      const node = document.createElement("button");
      node.type = "button";
      node.textContent = text;
      node.addEventListener("click", () => send(control));
      this.#controls.set(control, node);
      controls.append(node);
    };
    button("reset-resource", "Reset resource");
    button("refill-resource", "Refill resource");
    button("reset-cooldowns", "Reset cooldowns");
    button("clear-stats", "Clear statistics");
    row(section("Target"), "Selected", "target");
    this.#overlay.className = "training-geometry";
    this.#overlay.hidden = true;
    this.#overlay.setAttribute("aria-hidden", "true");
    parent.append(this.#overlay, this.#root);
  }

  update(projection: ProjectionView | null, project: Project): void {
    if (!projection?.viewer.training) {
      if (!this.#root.hidden) {
        this.#root.hidden = true;
        this.#overlay.hidden = true;
        this.#toggle.checked = false;
        this.#projection = null;
        this.#lines = null;
      }
      return;
    }
    this.#root.hidden = false;
    if (this.#projection !== projection) {
      this.#projection = projection;
      const view = wasm.trainingPanel(projection);
      if (!view) { return; }
      for (const [key, value] of Object.entries(view)) {
        const node = this.#values.get(key);
        if (node && typeof value === "string" && node.textContent !== value) { node.textContent = value; }
      }
      const history = view.log.join("\n");
      if (this.#log.textContent !== history) { this.#log.textContent = history; }
      this.#compact.textContent = ` · ${view.current} DPS · ${view.total} total`;
      for (const control of ["reset-resource", "refill-resource"] as const) {
        const node = this.#controls.get(control);
        if (node) {
          node.disabled = !view.resource;
          node.textContent = `${control === "reset-resource" ? "Reset" : "Refill"} ${view.resource || "resource"}`;
        }
      }
      this.#lines = this.#toggle.checked ? wasm.trainingGeometry(projection) : null;
    }
    this.#overlay.hidden = !this.#lines;
    if (!this.#lines) { return; }
    const canvas = this.#overlay;
    if (canvas.width !== window.innerWidth) { canvas.width = window.innerWidth; }
    if (canvas.height !== window.innerHeight) { canvas.height = window.innerHeight; }
    const context = canvas.getContext("2d");
    if (!context) { return; }
    context.clearRect(0, 0, canvas.width, canvas.height);
    context.lineWidth = 2;
    for (const [lines, color] of [[this.#lines.targets, "#67ea92"], [this.#lines.selected, "#ffd75e"], [this.#lines.strikes, "#ff906b"]] as const) {
      context.strokeStyle = color;
      context.beginPath();
      for (const [a,b] of lines) {
        if (!a || !b) { continue; }
        const start = project(a), end = project(b);
        if (start && end) { context.moveTo(...start); context.lineTo(...end); }
      }
      context.stroke();
    }
  }
}
