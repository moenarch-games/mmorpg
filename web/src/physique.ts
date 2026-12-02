/**
 * The picker's physique editor (#634, Atlas 5.1.i1370): the bounded local cosmetic morphs (bust
 * and glute fullness, jaw width and projection) in the Appearance panel. Appearance is cosmetic
 * only: every player has the same stature, health, damage and reach, so there are no build or
 * height presets, no proportion sliders and no stat preview. The value layout comes from
 * `mmorpg-core` through `mmorpg-wasm`; this module holds only labels, layout and the page's
 * edit state. Like every other appearance change (Atlas 6.4.i1331, 5.1.i1374) a slider previews
 * while dragged and is kept once let go; the creator's Undo changes puts the opened shape back.
 */

/** `physiqueModel()`'s JSON: the eleven values of the durable layout, the retired ones held neutral. */
export type PhysiqueModel = {
  scale: number;
  neutral: number;
  params: { key: string; cosmetic: boolean }[];
};

const LABELS: Readonly<Record<string, string>> = {
  bustFullness: "Bust fullness",
  gluteFullness: "Glute fullness",
  jawWidth: "Jaw width",
  jawProjection: "Jaw projection",
};

/** The cosmetic groups of the Appearance panel. */
const COSMETIC_GROUPS: readonly { title: string; keys: readonly string[] }[] = [
  { title: "Body", keys: ["bustFullness", "gluteFullness"] },
  { title: "Face structure", keys: ["jawWidth", "jawProjection"] },
];

export const label = (key: string): string => LABELS[key] ?? key;

/** `values` as the renderer's physique look: each cosmetic key to its value in [0, 1]; retired values are never drawn. */
export function physiqueLook(model: PhysiqueModel, values: readonly number[]): Record<string, number> {
  return Object.fromEntries(model.params.flatMap((param, index) =>
    param.cosmetic ? [[param.key, (values[index] ?? model.neutral) / model.scale]] : []));
}

export function neutralPhysique(model: PhysiqueModel): number[] {
  return model.params.map(() => model.neutral);
}

/** `values` with every retired value neutral, as `mmorpg-core` keeps them (#1370). */
export function cosmeticPhysique(model: PhysiqueModel, values: readonly number[]): number[] {
  return model.params.map((param, index) => (param.cosmetic ? values[index] ?? model.neutral : model.neutral));
}

/** Whether `values` is a valid fixed-point physique of `model`. */
export function isPhysique(model: PhysiqueModel, values: unknown): values is number[] {
  return Array.isArray(values) && values.length === model.params.length &&
    values.every((value) => Number.isInteger(value) && value >= 0 && value <= model.scale);
}

const PENDING_PREFIX = "mmorpg.pending-physique.v1.";
export type PendingStorage = Pick<Storage, "getItem" | "setItem">;

/**
 * Storage key of the physique a never-stored local character was confirmed with. The page keeps
 * it only until the first entry creates the character's durable record with it; from then the
 * record is the one source.
 */
export function pendingPhysiqueKey(characterId: string): string {
  if (!characterId) throw new Error("Character ID is required for the pending physique");
  return `${PENDING_PREFIX}${characterId}`;
}

export function savePendingPhysique(storage: PendingStorage, characterId: string, values: readonly number[]): void {
  storage.setItem(pendingPhysiqueKey(characterId), JSON.stringify(values));
}

/** The pending physique with retired values neutral, or null when there is none or it does not fit `model`. */
export function loadPendingPhysique(storage: PendingStorage, model: PhysiqueModel, characterId: string): number[] | null {
  const raw = storage.getItem(pendingPhysiqueKey(characterId));
  if (raw === null) return null;
  try {
    const values: unknown = JSON.parse(raw);
    return isPhysique(model, values) ? cosmeticPhysique(model, values) : null;
  } catch {
    return null;
  }
}

export type PhysiqueEditorOptions = {
  model: PhysiqueModel;
  /** Saves `values`; resolves the status to show, rejects with the reason it was not saved. */
  confirm(values: readonly number[]): Promise<string>;
  /** Where the jaw sliders go (#1374: the creator's Face group); beside the body's by default. */
  faceRoot?: HTMLElement;
};

const percent = (model: PhysiqueModel, value: number) => Math.round((value / model.scale) * 100);

/**
 * The cosmetic morphs inside the Appearance panel: a slider previews while dragged and is saved
 * once let go (#1374). A slider is enabled only when the player body draws it
 * (#635, loaded mesh capabilities): the others never pretend to change the preview.
 */
export class PhysiqueEditor {
  readonly #root: HTMLElement;
  readonly #options: PhysiqueEditorOptions;
  readonly #inputs: { index: number; input: HTMLInputElement; output: HTMLOutputElement }[] = [];
  readonly #disclosure: HTMLElement;
  readonly #cosmeticNote: HTMLElement;
  #capabilityKey = "";
  #supported: ReadonlySet<string> = new Set();
  readonly #status: HTMLElement;
  #saved: number[];
  #values: number[];
  #unavailable: string | null = null;
  #saving = false;
  #generation = 0;

  constructor(root: HTMLElement, options: PhysiqueEditorOptions) {
    this.#root = root;
    this.#options = options;
    const { model } = options;
    this.#saved = neutralPhysique(model);
    this.#values = [...this.#saved];
    const doc = root.ownerDocument;
    const element = <K extends keyof HTMLElementTagNameMap>(tag: K, className?: string, text?: string) => {
      const node = doc.createElement(tag);
      if (className) node.className = className;
      if (text !== undefined) node.textContent = text;
      return node;
    };

    const disclosure = element("p", "physique-disclosure", "Loading body shapes…");
    this.#disclosure = disclosure;

    const slider = (index: number) => {
      const key = model.params[index]!.key;
      const row = element("label", "physique-slider");
      const name = element("span", undefined, label(key));
      const input = element("input");
      input.type = "range";
      input.min = "0";
      input.max = "100";
      input.step = "1";
      input.dataset.physique = key;
      input.disabled = true;
      const output = element("output");
      input.addEventListener("input", () => {
        const next = [...this.#values];
        next[index] = Math.round((Number(input.value) / 100) * model.scale);
        this.#preview(next);
      });
      // Kept once let go, like every other appearance change (#1374).
      input.addEventListener("change", () => void this.#save());
      row.append(name, input, output);
      this.#inputs.push({ index, input, output });
      return row;
    };

    const groups = COSMETIC_GROUPS.map((group) => {
      const fieldset = element("fieldset", "physique-group physique-group--unavailable");
      fieldset.append(element("legend", undefined, group.title));
      for (const key of group.keys) {
        const index = model.params.findIndex((param) => param.key === key && param.cosmetic);
        if (index >= 0) fieldset.append(slider(index));
      }
      return fieldset;
    });
    const cosmeticNote = element("p", "physique-unavailable");
    this.#cosmeticNote = cosmeticNote;

    this.#status = element("p", "physique-status");
    this.#status.setAttribute("role", "status");

    const [body, face] = groups;
    if (options.faceRoot && face) {
      options.faceRoot.replaceChildren(face);
      root.replaceChildren(disclosure, body!, cosmeticNote, this.#status);
    } else {
      root.replaceChildren(disclosure, ...groups, cosmeticNote, this.#status);
    }
    this.#render();
  }

  /** Reconcile availability from the base/LOD actually loaded by the renderer. */
  setCapabilities(supported: readonly string[], female: boolean, knight = false): void {
    const key = JSON.stringify([supported, female, knight]);
    if (key === this.#capabilityKey) { return; }
    this.#capabilityKey = key;
    this.#supported = new Set(supported);
    const cosmetic = this.#options.model.params.filter((param) => param.cosmetic);
    this.#disclosure.textContent = supported.length === 0
      ? "Body shapes are not available yet."
      : "Cosmetic only: every body has the same height, health, damage and reach.";
    const unavailable = cosmetic.filter((param) => !supported.includes(param.key)).map((param) => label(param.key));
    const notes: string[] = [];
    if (supported.length > 0 && unavailable.length > 0) { notes.push(`Unavailable on this body: ${unavailable.join(", ")}. Saved values are kept.`); }
    if (female) {
      notes.push(knight
        ? "This body wears the archer outfit, or fitted knight armor for Warden and equipped armor. Other class outfits are unavailable."
        : "This body wears the fitted archer outfit; class armor is unavailable.");
      notes.push("Ranger cap, iron helm, buzzed and parted hair are unavailable. Saved choices are kept; choose hood, long hair or bald.");
    }
    this.#cosmeticNote.textContent = notes.join(" ");
    this.#cosmeticNote.hidden = notes.length === 0;
    this.#render();
    for (const group of this.#root.querySelectorAll<HTMLElement>(".physique-group")) {
      const inputs = [...group.querySelectorAll<HTMLInputElement>("input")];
      group.classList.toggle("physique-group--unavailable", inputs.length > 0 && inputs.every((input) => !this.#supported.has(input.dataset.physique ?? "")));
    }
  }

  /** The values on screen, saved or not. */
  get values(): number[] {
    return [...this.#values];
  }

  /** The saved values, which the world draws. */
  get savedValues(): number[] {
    return [...this.#saved];
  }

  /** Whether the values on screen differ from the saved ones. */
  get dirty(): boolean {
    return this.#values.some((value, index) => value !== this.#saved[index]);
  }

  /** Shows `values` (retired ones held neutral) as the saved shape, discarding unsaved edits. */
  load(values: readonly number[], status: string): void {
    this.#generation += 1;
    this.#saved = cosmeticPhysique(this.#options.model, values);
    this.#values = [...this.#saved];
    this.#status.textContent = status;
    this.#render();
  }

  /** Shows and saves `values` (Randomize and Undo changes, #1374); retired values are held neutral. */
  commit(values: readonly number[]): void {
    this.#values = cosmeticPhysique(this.#options.model, values);
    this.#render();
    void this.#save();
  }

  /** Disables saving with `reason` shown, or enables it again with null. */
  setUnavailable(reason: string | null): void {
    if (reason === this.#unavailable) return;
    this.#unavailable = reason;
    if (reason) this.#status.textContent = reason;
    this.#render();
  }

  #preview(values: number[]): void {
    this.#values = values;
    this.#status.textContent = this.dirty ? "Previewing · let go to keep it." : "Matches the saved shape.";
    this.#render();
  }

  async #save(): Promise<void> {
    if (!this.dirty || this.#saving || this.#unavailable) return;
    this.#saving = true;
    this.#render();
    const values = [...this.#values];
    const generation = this.#generation;
    try {
      const status = await this.#options.confirm(values);
      // Another character loaded meanwhile: its values stay on screen.
      if (generation === this.#generation) {
        this.#saved = values;
        this.#status.textContent = status;
      }
    } catch (error) {
      if (generation === this.#generation) {
        this.#status.textContent = `Shape not saved: ${error instanceof Error ? error.message : String(error)}`;
      }
    } finally {
      this.#saving = false;
      this.#render();
      // A change made while saving is kept next.
      if (generation === this.#generation && this.#values.some((value, index) => value !== values[index])) {
        void this.#save();
      }
    }
  }

  #render(): void {
    const { model } = this.#options;
    for (const { index, input, output } of this.#inputs) {
      const param = model.params[index]!;
      input.disabled = this.#unavailable !== null || !this.#supported.has(param.key);
      const shown = percent(model, this.#values[index]!);
      input.value = String(shown);
      input.setAttribute("aria-valuetext", `${shown}%`);
      output.textContent = `${shown}%`;
    }
    this.#root.dataset.dirty = String(this.dirty);
  }
}
