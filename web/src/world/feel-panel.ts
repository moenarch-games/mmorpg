/**
 * The dev feel panel (#1763): F6 in a dev build (or with `?feel`) opens every movement and combat feel knob of
 * `content/feel/movement.json` and `content/feel/combat.json`, while the page hosts the world itself (the local world,
 * a scenario such as the combat sandbox). The model is `mmorpg-wasm`'s `FeelPanel`: it edits the files' own text, checks
 * each change with the zone's loaders and plays it live, so the local zone moves and fights by it from the next tick
 * and the presentation (body turn, camera follow, hit-stop, hit feedback, hit sounds) at once. "Save as preset" writes
 * the two files through the dev server (`scripts/content-reload.ts`), whose tuning loop then reloads on them (#1591).
 */

/** The dev server's endpoint a preset is saved to (`scripts/content-reload.ts`'s `FEEL_SAVE_PATH`). */
const FEEL_SAVE_PATH = "/__mmorpg/feel";

/** One knob as the model lists it. */
export interface FeelKnob {
  id: string;
  group: string;
  label: string;
  unit: string;
  min: number;
  max: number;
  step: number;
  authoritative: boolean;
  value: number | null;
}

/** The subset of `mmorpg-wasm`'s `FeelPanel` the view drives. */
export interface FeelModel {
  knobs(): string;
  set(id: string, value: number): string;
  revert(): void;
  edited(): boolean;
  texts(): string;
  saved(): void;
}

function node<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: (Node | string)[]):
  HTMLElementTagNameMap[K] {
  const made = Object.assign(document.createElement(tag), props);
  made.append(...children);
  return made;
}

/** A knob's value as it reads: milliseconds whole, metres and decibels to two places. */
export function readout(knob: FeelKnob, value: number): string {
  const digits = knob.step < 1 ? 2 : 0;
  return `${value.toFixed(digits)} ${knob.unit}`;
}

export class FeelPanelView {
  readonly #root = node("aside", { className: "training-panel feel-panel", hidden: true });
  readonly #rows = node("div", { className: "feel-knobs" });
  readonly #status = node("p", { className: "feel-status" });
  readonly #edited = node("span", { className: "feel-edited" });
  #model: FeelModel | null = null;
  readonly #inputs = new Map<string, { input: HTMLInputElement; shown: HTMLOutputElement; knob: FeelKnob }>();

  /** `create` makes the model when the panel first opens; `canSave` is whether a dev server takes a preset. */
  constructor(parent: HTMLElement, private readonly create: () => FeelModel, private readonly canSave: boolean) {
    this.#root.setAttribute("aria-label", "Feel");
    const save = node("button", { type: "button", disabled: !canSave, title: canSave ? "" : "Saving needs bun run dev" }, "Save as preset");
    save.addEventListener("click", () => void this.#save());
    const revert = node("button", { type: "button" }, "Revert");
    revert.addEventListener("click", () => {
      this.#model?.revert();
      this.#refresh("Back to the saved files.", true);
    });
    const close = node("button", { type: "button" }, "Close (F6)");
    close.addEventListener("click", () => this.toggle());
    this.#root.append(
      node("h3", {}, "Feel ", this.#edited),
      node("p", { className: "feel-note" }, "● zone knobs: the local world moves and fights by them from the next tick. The rest is presentation and plays at once."),
      this.#rows,
      node("div", { className: "feel-actions" }, save, revert, close),
      this.#status,
    );
    parent.append(this.#root);
  }

  get open(): boolean { return !this.#root.hidden; }

  /** Opens or closes the panel; closing keeps the tuning playing. */
  toggle(): void {
    if (!this.#model) {
      this.#model = this.create();
      this.#build();
    }
    this.#root.hidden = !this.#root.hidden;
  }

  /** Closes it without dropping the tuning (another world took over). */
  hide(): void { this.#root.hidden = true; }

  #knobs(): FeelKnob[] {
    return this.#model ? JSON.parse(this.#model.knobs()) as FeelKnob[] : [];
  }

  #build(): void {
    let group: HTMLElement | null = null;
    let heading = "";
    for (const knob of this.#knobs()) {
      if (knob.group !== heading || !group) {
        heading = knob.group;
        group = node("details", { open: true }, node("summary", {}, heading));
        this.#rows.append(group);
      }
      const input = node("input", { type: "range", name: knob.id, min: String(knob.min), max: String(knob.max), step: String(knob.step) });
      const shown = node("output", {});
      input.addEventListener("input", () => this.#set(knob, Number(input.value)));
      const label = node("label", { className: "feel-knob" }, `${knob.authoritative ? "● " : ""}${knob.label}`, input, shown);
      group.append(label);
      this.#inputs.set(knob.id, { input, shown, knob });
    }
    this.#refresh("", true);
  }

  #set(knob: FeelKnob, value: number): void {
    if (!this.#model) { return; }
    const error = this.#model.set(knob.id, value);
    this.#refresh(error, error === "");
  }

  #refresh(message: string, fine: boolean): void {
    for (const knob of this.#knobs()) {
      const row = this.#inputs.get(knob.id);
      if (!row || knob.value === null) { continue; }
      if (document.activeElement !== row.input || !fine) { row.input.value = String(knob.value); }
      row.shown.value = readout(knob, knob.value);
    }
    this.#edited.textContent = this.#model?.edited() ? "· edited" : "";
    this.#status.textContent = message;
    this.#status.classList.toggle("feel-error", !fine);
  }

  async #save(): Promise<void> {
    if (!this.#model || !this.canSave) { return; }
    try {
      const response = await fetch(FEEL_SAVE_PATH, { method: "POST", headers: { "Content-Type": "application/json" }, body: this.#model.texts() });
      if (!response.ok) { throw new Error(await response.text() || `the dev server answered ${response.status}`); }
      this.#model.saved();
      this.#refresh("Saved content/feel/movement.json and combat.json.", true);
    } catch (error) {
      this.#refresh(`Not saved: ${error instanceof Error ? error.message : String(error)}`, false);
    }
  }
}
