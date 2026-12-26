import { frontEndModes, gameMenu, resetCharacterConfirmation, resetCharacterLabel, type Confirmation, type FrontEndMode, type ModeCard } from "./generated/mmorpg-wasm/mmorpg_wasm.js";

/**
 * The browser's modes until the zone simulation's module has loaded, so the page opens on the screen its address asks
 * for; `tests/front-end.test.ts` holds them to the shared front end.
 */
export const OPENING_CARDS: readonly ModeCard[] = [
  { mode: "world", screen: "characters", label: "Greyhaven Vale", heading: "Choose your character", tagline: "Your characters and how they look" },
  { mode: "battle-royale", screen: "loadout", label: "Battle Royale", heading: "Pick your loadout", tagline: "Class, equipment and a look for this match" },
];

/**
 * The selection screen's mode tabs (`mmorpg_client_model::front_end`, drawn the same by the native
 * client): Greyhaven Vale opens the Characters screen, Battle Royale the Loadout screen. The tabs
 * drive the page's activity choice, which owns the rest of the switch.
 */
export class ModeTabs {
  readonly #nav: HTMLElement;
  readonly #activity: HTMLSelectElement;
  readonly #title: HTMLElement;
  readonly #tagline: HTMLElement;
  #cards: readonly ModeCard[] = OPENING_CARDS;

  constructor(nav: HTMLElement, activity: HTMLSelectElement, title: HTMLElement, tagline: HTMLElement) {
    this.#nav = nav; this.#activity = activity; this.#title = title; this.#tagline = tagline;
    activity.addEventListener("change", () => this.sync());
    nav.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") { return; }
      event.preventDefault();
      const index = this.#cards.findIndex((card) => card.mode === this.#activity.value);
      const next = this.#cards[(index + (event.key === "ArrowRight" ? 1 : this.#cards.length - 1)) % this.#cards.length];
      if (next) { this.#choose(next.mode); this.#nav.querySelector<HTMLElement>(`[data-mode="${next.mode}"]`)?.focus(); }
    });
    this.#draw();
  }

  /** Takes the shared front end's own cards once the zone simulation's module has loaded. */
  ready(): void {
    this.#cards = frontEndModes();
    this.#draw();
  }

  #draw(): void {
    this.#nav.replaceChildren(...this.#cards.map((card) => {
      const tab = document.createElement("button");
      tab.type = "button";
      tab.role = "tab";
      tab.className = "mode-tab";
      tab.dataset.mode = card.mode;
      tab.textContent = card.label;
      tab.addEventListener("click", () => this.#choose(card.mode));
      return tab;
    }));
    this.sync();
  }

  /** The current mode's card. */
  get current(): ModeCard | undefined {
    return this.#cards.find((card) => card.mode === this.#activity.value);
  }

  /** Follows the activity choice: the selected tab, the heading and its tagline. */
  sync(): void {
    const current = this.current;
    for (const tab of this.#nav.querySelectorAll<HTMLButtonElement>(".mode-tab")) {
      const selected = tab.dataset.mode === current?.mode;
      tab.setAttribute("aria-selected", String(selected));
      tab.tabIndex = selected ? 0 : -1;
      tab.disabled = this.#activity.disabled;
    }
    if (current) {
      this.#title.textContent = current.heading;
      this.#tagline.textContent = current.tagline;
    }
  }

  #choose(mode: FrontEndMode): void {
    if (this.#activity.disabled || this.#activity.value === mode) { return; }
    this.#activity.value = mode;
    this.#activity.dispatchEvent(new Event("change"));
  }
}

/** The browser tab's title: the screen or world the visitor is in, then the game. */
export function pageTitle(mode: FrontEndMode, inside: "world" | "practice" | "arena" | "scenario" | null): string {
  switch (inside) {
    case "practice": return "Practice arena · Battle Royale";
    case "arena": return "Match · Battle Royale";
    case "scenario": return "Review scenario · Greyhaven MMORPG";
    case "world": return "Greyhaven Vale · Greyhaven MMORPG";
    case null: return mode === "battle-royale" ? "Pick your loadout · Battle Royale" : "Choose your character · Greyhaven MMORPG";
  }
}

/**
 * Labels the game menu's buttons (#636) for `mode` from the shared front end; a button whose
 * action the mode's menu lacks (Reset Character outside Greyhaven, #1525) is hidden.
 */
export function labelGameMenu(mode: FrontEndMode, buttons: Partial<Record<string, HTMLButtonElement>>): void {
  const entries = gameMenu(mode);
  for (const [action, button] of Object.entries(buttons)) {
    const entry = entries.find((candidate) => candidate.action === action);
    if (!button) { continue; }
    button.hidden = !entry;
    if (entry) { button.textContent = entry.label; }
  }
}

/** What Reset Character (#1525) explains before the player confirms it, from the shared front end. */
export function resetCharacterPrompt(): Confirmation {
  return resetCharacterConfirmation();
}

/** The game menu's Reset Character label (#1588): with the time its cooldown still runs, from the shared front end. */
export function resetCharacterButtonLabel(resetCooldownTicks: number): string {
  return resetCharacterLabel(resetCooldownTicks);
}
