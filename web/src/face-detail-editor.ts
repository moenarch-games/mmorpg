import type { FaceDetail } from "./character-customization";
import type { FaceEditorOptions } from "./world/character-picker";

/** What the face detail editor reports (#1372): a live preview while a slider moves, a kept change when it settles. */
export type FaceDetailEvents = {
  /** The detail being dragged: draw it, keep nothing yet. */
  preview(detail: FaceDetail): void;
  /** A settled change, named for the save status; a preset (or Reset) also sets the face feature options, the rest at their defaults. */
  commit(detail: FaceDetail, change: string, features?: Readonly<Record<string, string>>): void;
};

/** The groups the bodies' face controls carry, in the editor's order, with their headings. */
const GROUPS: readonly [string, string][] = [
  ["face", "Face & cheeks"], ["jaw", "Jaw & chin"], ["brows", "Brows"], ["eyes", "Eyes"], ["nose", "Nose"], ["mouth", "Lips & mouth"],
];

/** A linear skin colour the tone stops multiply, so the slider's track previews the tones (sRGB below). */
const SKIN = [0.62, 0.36, 0.24] as const;
const srgb = (c: number) => Math.round(255 * (c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055));

/**
 * The Appearance section's face detail (#1372): the body's authored presets, its skin tone, iris and age, each face
 * control as a slider in its group, and the complexion marks, all from the shared editor metadata the body's published
 * descriptor offers (`units::face::editor_options`). A capability the body lacks is not shown, so no control is inert.
 * Each part goes to its creator group (#1374, the shared `creator::layout`): the presets and face, jaw and chin controls to
 * the Face group, the iris, brow and eye controls to Eyes & brows, the nose and mouth controls to Nose & mouth, and the
 * skin tone, age and complexion marks to Skin & complexion.
 */
export class FaceDetailEditor {
  readonly #slots: Readonly<Record<string, HTMLElement>>;
  readonly #groupOf: (controlGroup: string) => string;
  readonly #events: FaceDetailEvents;
  #options: FaceEditorOptions | null | undefined;
  #detail: FaceDetail = {};
  #sliders = new Map<string, HTMLInputElement>();
  #buttons: { kind: "iris" | "age"; id: string; button: HTMLButtonElement }[] = [];

  /** `slots` holds each creator group's container by group id; `groupOf` names the group of a descriptor control group. */
  constructor(slots: Readonly<Record<string, HTMLElement>>, groupOf: (controlGroup: string) => string, events: FaceDetailEvents) {
    this.#slots = slots;
    this.#groupOf = groupOf;
    this.#events = events;
  }

  /** Shows the controls of `options` (rebuilt only when they change) at `detail`. */
  show(options: FaceEditorOptions | null | undefined, detail: FaceDetail): void {
    if (options !== this.#options) {
      this.#options = options;
      this.#build(options ?? null);
      this.sync(detail);
    } else if (detail !== this.#detail) {
      this.sync(detail);
    }
  }

  /** Moves every control to `detail`. */
  sync(detail: FaceDetail): void {
    this.#detail = detail;
    for (const [key, slider] of this.#sliders) {
      const value = this.#value(key);
      if (document.activeElement !== slider) { slider.value = String(value); }
    }
    for (const { kind, id, button } of this.#buttons) {
      const chosen = (kind === "iris" ? detail.iris ?? "brown" : detail.age ?? "adult") === id;
      button.classList.toggle("is-selected", chosen);
      button.setAttribute("aria-pressed", String(chosen));
    }
  }

  /** The current value of slider `key`: `tone`, `control:<key>` or `mark:<key>`. */
  #value(key: string): number {
    const [kind, id = ""] = key.split(":");
    if (kind === "tone") { return this.#detail.skinTone ?? this.#options?.skinTone?.default ?? 0.2; }
    if (kind === "control") { return this.#detail.controls?.[id] ?? 0.5; }
    return this.#detail.marks?.[id] ?? 0;
  }

  /** `detail` with slider `key` at `value`; a control back at 0.5 or a mark at 0 is left out. */
  #with(key: string, value: number): FaceDetail {
    const [kind, id = ""] = key.split(":");
    if (kind === "tone") { return { ...this.#detail, skinTone: value }; }
    const field = kind === "control" ? "controls" : "marks";
    const values = { ...(this.#detail[field] ?? {}) };
    if (value === (kind === "control" ? 0.5 : 0)) { delete values[id]; } else { values[id] = value; }
    return { ...this.#detail, [field]: values };
  }

  #build(options: FaceEditorOptions | null): void {
    this.#sliders = new Map();
    this.#buttons = [];
    if (!options) {
      const status = document.createElement("p");
      status.className = "face-status";
      status.textContent = "This body offers no face detail; the authored face is shown.";
      this.#fill({ face: [status] });
      return;
    }
    const parts: Record<string, HTMLElement[]> = {};
    const add = (group: string, ...elements: HTMLElement[]) => { (parts[group] ??= []).push(...elements); };
    if (options.presets.length > 0) {
      const presets = row("face-presets");
      for (const preset of options.presets) {
        presets.append(button(preset.label, "hair-option", () => {
          const detail = { ...this.#detail, controls: { ...preset.controls } };
          this.#events.commit(detail, `${preset.label} face`, preset.features ?? {});
        }));
      }
      presets.append(button("Reset", "hair-option", () => this.#events.commit({}, "Authored face", {})));
      add("presets", heading("Starting faces"), presets);
    }
    if (options.skinTone) {
      const stops = options.skinTone.stops.map(({ factor }) => `rgb(${SKIN.map((c, i) => srgb(c * (factor[i] ?? 1))).join(", ")})`);
      const tone = this.#slider("tone", "Skin tone", 0, 1, 0.01);
      tone.input.style.setProperty("--tone-track", `linear-gradient(to right, ${stops.join(", ")})`);
      tone.input.classList.add("face-tone");
      add("skin", tone.label);
    }
    for (const [kind, list, label] of [["iris", options.irises, "Eyes"], ["age", options.ages, "Age"]] as const) {
      if (list.length === 0) { continue; }
      const choices = row("hair-options");
      choices.setAttribute("aria-label", label);
      for (const option of list) {
        const choice = button(option.label, "hair-option", () => {
          this.#events.commit({ ...this.#detail, [kind]: option.id }, `${label}: ${option.label}`);
        });
        choice.setAttribute("aria-pressed", "false");
        this.#buttons.push({ kind, id: option.id, button: choice });
        choices.append(choice);
      }
      add(kind === "iris" ? "eyes" : "skin", heading(label), choices);
    }
    for (const [group, title] of GROUPS) {
      const controls = options.controls.filter((control) => (control.group ?? "face") === group);
      if (controls.length === 0) { continue; }
      const details = document.createElement("details");
      details.className = "face-group";
      details.open = true;
      const summary = document.createElement("summary");
      summary.textContent = title;
      details.append(summary, ...controls.map((control) => this.#slider(`control:${control.id}`, control.label, 0, 1, 0.01).label));
      add(this.#groupOf(group), details);
    }
    if (options.marks.length > 0) {
      const details = document.createElement("details");
      details.className = "face-group";
      details.open = true;
      const summary = document.createElement("summary");
      summary.textContent = "Complexion";
      details.append(summary, ...options.marks.map((mark) => this.#slider(`mark:${mark.id}`, mark.label, 0, 1, 0.05).label));
      add("skin", details);
    }
    this.#fill(parts);
  }

  /** Gives every slot its parts, emptying the others. */
  #fill(parts: Readonly<Record<string, HTMLElement[]>>): void {
    for (const [group, slot] of Object.entries(this.#slots)) {
      slot.replaceChildren(...(parts[group] ?? []));
    }
  }

  /** A labelled range input for slider `key`: previews while dragged, commits once let go. */
  #slider(key: string, text: string, min: number, max: number, step: number): { label: HTMLLabelElement; input: HTMLInputElement } {
    const label = document.createElement("label");
    label.className = "face-slider";
    const name = document.createElement("span");
    name.textContent = text;
    const input = document.createElement("input");
    input.type = "range";
    input.min = String(min);
    input.max = String(max);
    input.step = String(step);
    input.dataset.faceDetail = key;
    input.addEventListener("input", () => {
      this.#detail = this.#with(key, Number(input.value));
      this.#events.preview(this.#detail);
    });
    input.addEventListener("change", () => {
      this.#events.commit(this.#with(key, Number(input.value)), text);
    });
    label.append(name, input);
    this.#sliders.set(key, input);
    return { label, input };
  }
}

function row(className: string): HTMLDivElement {
  const element = document.createElement("div");
  element.className = className;
  return element;
}

function heading(text: string): HTMLParagraphElement {
  const element = document.createElement("p");
  element.className = "panel-label face-detail-label";
  element.textContent = text;
  return element;
}

function button(text: string, className: string, click: () => void): HTMLButtonElement {
  const element = document.createElement("button");
  element.type = "button";
  element.className = className;
  element.textContent = text;
  element.addEventListener("click", click);
  return element;
}
