import type { ProjectionView } from "../../replication";
import { entityKey } from "../../entity-ref";
import { wasm } from "../../wasm";
import type { NameplateView } from "../../generated/mmorpg-wasm/mmorpg_wasm.js";

export type { NameplateView } from "../../generated/mmorpg-wasm/mmorpg_wasm.js";

import type { NameplateMode } from "../../settings/preferences";

export type { NameplateMode } from "../../settings/preferences";

/** A world point's place on the page in CSS pixels, or null behind the eye. */
export type ScreenPoint = (point: readonly [number, number, number]) => { x: number; y: number } | null;

/** One unit the frame draws: its identity and its nameplate anchor above the head, in metres. */
export type LabelledUnit = { entity: { kind: string; id: number }; label: readonly [number, number, number] };

type PlateNode = {
  root: HTMLElement;
  level: HTMLElement;
  name: HTMLElement;
  bar: HTMLElement;
  fill: HTMLElement;
  trail: HTMLElement;
  /** The values last written, so a steady plate writes nothing but its place. */
  text: string;
  state: string;
  health: string;
};

/** Floats per arranged plate: index, x, y, alpha, scale, body height (`mmorpg-wasm`'s `PLACED_STRIDE`). */
const STRIDE = 6;

function element(tag: string, className: string): HTMLElement {
  const node = document.createElement(tag);
  node.className = className;
  return node;
}

/**
 * Overhead nameplates over the browser's world (#1651, Atlas 5.2.i1651): `mmorpg-client-model`'s
 * `nameplates` rules decide which units carry a plate, how loud it is and where a crowd's plates
 * go; this layer only keeps one pooled DOM plate per shown unit and moves it. Both renderers
 * (WebGL 2 and WebGPU) draw under the same layer, so the plates look the same on both. A plate
 * shows only what the projection gives the viewer.
 */
export class NameplateLayer {
  readonly #root: HTMLElement;
  readonly #rules = new wasm.Nameplates();
  readonly #plates = new Map<string, PlateNode>();
  readonly #seen = new Set<string>();
  readonly #labels = new Map<string, LabelledUnit>();
  /** Each shown quest NPC's plate top, where its marker hangs (#1648 keeps the marker's meaning). */
  readonly markerPoints = new Map<number, { x: number; y: number }>();
  #views: readonly NameplateView[] = [];
  #observed: ProjectionView | null = null;
  #quests = "";
  #mode: NameplateMode = "all";
  #scale = 1;
  #fresh = false;
  #points = new Float32Array(0);

  constructor(root: HTMLElement) {
    this.#root = root;
  }

  /** The Settings choices: which plates show and their size. */
  setOptions(mode: NameplateMode, scale: number): void {
    this.#mode = mode;
    this.#scale = scale;
    // Without enemy selection, Relevant keeps every nearby hostile's health visible.
    this.#rules.setOptions(this.#fresh && mode === "selected" ? "relevant" : mode, scale);
    this.#observed = null;
  }

  setFreshFight(fresh: boolean): void {
    if (this.#fresh === fresh) { return; }
    this.#fresh = fresh;
    this.setOptions(this.#mode, this.#scale);
  }

  /** Under reduced motion no plate animates its lost health. */
  setReducedMotion(reduced: boolean): void {
    this.#root.dataset.reducedMotion = String(reduced);
  }

  /**
   * Places this frame's plates. `questNpcs` carry a quest marker; `provisional` is the locally
   * predicted health of the selection, shown until the zone answers (as the target frame does).
   */
  update(
    projection: ProjectionView,
    questNpcs: readonly number[],
    units: readonly LabelledUnit[],
    project: ScreenPoint,
    eye: readonly [number, number, number],
    viewport: { width: number; height: number },
    provisional?: { key: string; health: number },
  ): void {
    const quests = questNpcs.join(",");
    if (projection !== this.#observed || quests !== this.#quests) {
      this.#views = this.#rules.observe(projection, Uint32Array.from(questNpcs));
      this.#observed = projection;
      this.#quests = quests;
    }
    const views = this.#views;
    this.#labels.clear();
    for (const unit of units) {
      this.#labels.set(entityKey(unit.entity as never), unit);
    }
    if (this.#points.length < views.length * 3) {
      this.#points = new Float32Array(views.length * 3);
    }
    const points = this.#points;
    for (let index = 0; index < views.length; index += 1) {
      const unit = this.#labels.get(entityKey(views[index]!.entity));
      const at = unit ? project(unit.label) : null;
      points[index * 3] = at ? at.x : Number.NaN;
      points[index * 3 + 1] = at ? at.y : Number.NaN;
      points[index * 3 + 2] = unit ? Math.hypot(unit.label[0] - eye[0], unit.label[1] - eye[1], unit.label[2] - eye[2]) : Number.NaN;
    }
    const placed = this.#rules.arrange(points.subarray(0, views.length * 3), viewport.width, viewport.height);    this.#seen.clear();
    this.markerPoints.clear();
    for (let at = 0; at + STRIDE <= placed.length; at += STRIDE) {
      const view = views[placed[at]!]!;
      const key = entityKey(view.entity);
      this.#seen.add(key);
      const plate = this.#plate(key);
      const x = placed[at + 1]!;
      const y = placed[at + 2]!;
      const alpha = placed[at + 3]!;
      const scale = placed[at + 4]!;
      const body = placed[at + 5]!;
      const health = provisional?.key === key && view.health !== null && view.health !== undefined ? provisional.health : view.health;
      this.#write(plate, view, health ?? null);
      plate.root.style.transform = `translate(${x.toFixed(1)}px, ${y.toFixed(1)}px) translate(-50%, -100%) scale(${scale.toFixed(3)})`;
      plate.root.style.opacity = alpha >= 0.999 ? "" : alpha.toFixed(2);
      if (view.entity.kind === "npc") {
        // The marker sits over the name, scaled with the plate.
        this.markerPoints.set(view.entity.id, { x, y: y - body - 1 });
      }
    }
    for (const [key, plate] of this.#plates) {
      if (!this.#seen.has(key)) {
        plate.root.remove();
        this.#plates.delete(key);
      }
    }
  }

  /** The last arrangement's rectangle tests, for the work evidence. */
  get overlapTests(): number {
    return this.#rules.overlapTests();
  }

  /** Every plate's text, for tests. */
  plateTexts(): string[] {
    return [...this.#plates.values()].map((plate) => plate.text);
  }

  clear(): void {
    for (const plate of this.#plates.values()) { plate.root.remove(); }
    this.#plates.clear();
    this.markerPoints.clear();
    this.#observed = null;
  }

  #plate(key: string): PlateNode {
    let plate = this.#plates.get(key);
    if (!plate) {
      const root = element("div", "nameplate");
      const line = element("div", "nameplate-line");
      const level = element("span", "nameplate-level");
      const name = element("span", "nameplate-name");
      line.append(level, name);
      const bar = element("div", "nameplate-bar");
      const trail = element("span", "nameplate-trail");
      const fill = element("span", "nameplate-fill");
      bar.append(trail, fill);
      root.append(line, bar);
      this.#root.append(root);
      plate = { root, level, name, bar, fill, trail, text: "", state: "", health: "" };
      this.#plates.set(key, plate);
    }
    return plate;
  }

  #write(plate: PlateNode, view: NameplateView, health: number | null): void {
    const text = `${view.level ?? ""}|${view.name}`;
    if (plate.text !== text) {
      plate.text = text;
      plate.level.textContent = view.level === null || view.level === undefined ? "" : String(view.level);
      plate.level.hidden = view.level === null || view.level === undefined;
      plate.name.textContent = view.name;
    }
    const state = `${view.tone}|${view.emphasis}|${view.tapped}|${health === null}`;
    if (plate.state !== state) {
      plate.state = state;
      plate.root.dataset.tone = view.tone;
      plate.root.dataset.emphasis = view.emphasis;
      plate.root.dataset.tapped = String(view.tapped);
      plate.bar.hidden = health === null;
    }
    const share = health === null ? "" : `${Math.max(0, Math.min(100, health)).toFixed(1)}%`;
    if (plate.health !== share) {
      plate.health = share;
      plate.fill.style.width = share;
      plate.trail.style.width = share;
    }
  }
}
