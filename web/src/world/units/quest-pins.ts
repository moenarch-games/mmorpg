import type { QuestSheet } from "../../replication";
import { wasm } from "../../wasm";
import type { TrackerRow } from "./quest-state";

/**
 * Where the quests pinned to the HUD tracker (#1648, Atlas 5.2.i1648) live: this browser's local storage, as one
 * JSON object from `world/character` to quest IDs in the player's order. A local presentation preference; nothing is
 * sent and the zone's quest state is unchanged.
 */
export const QUEST_PINS_KEY = "mmorpg.questPins.v1";

type PinStore = Pick<Storage, "getItem" | "setItem">;

function pageStorage(): PinStore | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/**
 * The entered character's tracked quests over the shared client model's pins: up to three, in the order chosen, never
 * switched by acceptance, progress or proximity; a quest leaving the sheet (hand-in, abandonment) loses its pin.
 */
export class TrackedQuests {
  readonly #storage: () => PinStore | null;
  #pins: InstanceType<typeof wasm.QuestPins> | null = null;
  #scoped = false;
  /** The limit's explanation after a refused Track, until the next press. */
  notice = "";

  constructor(storage: () => PinStore | null = pageStorage) {
    this.#storage = storage;
  }

  get #model(): InstanceType<typeof wasm.QuestPins> {
    this.#pins ??= new wasm.QuestPins("", "", "");
    return this.#pins;
  }

  #read(): string {
    try {
      return this.#storage()?.getItem(QUEST_PINS_KEY) ?? "";
    } catch {
      return "";
    }
  }

  /** The pins `character` keeps in `world` (local play, a host); switching either never mixes selections. */
  select(world: string, character: string): void {
    this.#pins?.free();
    this.#pins = new wasm.QuestPins(this.#read(), world, character);
    this.#scoped = true;
    this.notice = "";
  }

  get tracked(): number[] { return Array.from(this.#model.tracked()); }
  label(quest: number): string { return this.#model.buttonLabel(quest); }

  /** Tracks or untracks `quest`; a full tracker explains its limit instead of evicting one. */
  toggle(quest: number): void {
    if (this.#model.toggle(quest) === "full") {
      this.notice = wasm.QuestPins.limitText();
      return;
    }
    this.notice = "";
    this.#save();
  }

  /** Drops the pins of quests the received sheet no longer holds. */
  observe(sheet: QuestSheet): void {
    if (this.#model.retainActive(sheet)) {
      this.notice = "";
      this.#save();
    }
  }

  rows(sheet: QuestSheet): TrackerRow[] { return this.#model.rows(sheet); }

  #save(): void {
    if (!this.#scoped) { return; }
    try {
      this.#storage()?.setItem(QUEST_PINS_KEY, this.#model.save(this.#read()));
    } catch {
      // Storage refused (private mode, quota): the pins last for this visit.
    }
  }
}
