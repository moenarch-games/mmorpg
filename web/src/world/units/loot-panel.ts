import type { EntityRef } from "../../entity-ref";
import type { ProjectionView } from "../../replication";
import type { ContentCatalog } from "../catalog";
import { LootState, type LootIntent } from "./loot-state";

export type LootElements = {
  panel: HTMLElement;
  toggle: HTMLButtonElement;
  close: HTMLButtonElement;
  title: HTMLElement;
  rewards: HTMLElement;
  claim: HTMLButtonElement;
  feedback: HTMLElement;
  copper: HTMLElement;
};

/** Chooses from received ownership flags; core decides selection and claim eligibility. */
export function lootTarget(snapshot: ProjectionView): EntityRef | null {
  if (snapshot.viewer.dead || snapshot.viewer.fight) {
    return null;
  }
  const units = snapshot.units;
  if (units.count === 0) {
    return null;
  }
  const corpse = (index: number) => units.kind(index) === "creature" && units.has(index, "lootable");
  const selected = units.indexOf(snapshot.viewer.target);
  if (selected >= 0 && corpse(selected)) {
    return { kind: "creature", id: units.id(selected) };
  }
  // The viewer leads the records: the nearest lootable corpse to it, the lowest id on a tie.
  let nearest = -1;
  let nearestDistance = Infinity;
  for (let index = 0; index < units.count; index += 1) {
    if (!corpse(index)) { continue; }
    const x = units.x(index) - units.x(0);
    const y = units.y(index) - units.y(0);
    const z = units.z(index) - units.z(0);
    const distance = x * x + y * y + z * z;
    if (distance < nearestDistance || (distance === nearestDistance && units.id(index) < units.id(nearest))) {
      nearest = index;
      nearestDistance = distance;
    }
  }
  return nearest >= 0 ? { kind: "creature", id: units.id(nearest) } : null;
}

/** Accessible received rewards and claim intent. No local settlement or reward generation. */
export class LootPanel {
  readonly #state = new LootState();
  readonly #elements: LootElements;
  readonly #send: (intent: LootIntent) => void;
  readonly #onOpen: () => void;
  #catalog: ContentCatalog | null = null;
  #name = "Corpse loot";
  #empty = "Select an owned corpse and move within reach.";

  constructor(elements: LootElements, send: (intent: LootIntent) => void, onOpen: () => void) {
    this.#elements = elements;
    this.#send = send;
    this.#onOpen = onOpen;
    elements.toggle.addEventListener("click", () => this.toggle());
    elements.close.addEventListener("click", () => this.close());
    elements.claim.addEventListener("click", () => {
      const intent = this.#state.claimIntent();
      if (intent !== null) {
        this.#send(intent);
      }
      this.#render();
    });
    elements.panel.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        this.close();
      }
    });
    this.reset();
  }

  load(catalog: ContentCatalog): void { this.#catalog = catalog; }

  reset(snapshot: ProjectionView | null = null): void {
    this.#state.reset(snapshot);
    this.#name = "Corpse loot";
    this.#empty = snapshot?.viewer.fight ? "Move within reach of a corpse with rewards." : "Select an owned corpse and move within reach.";
    this.#elements.panel.hidden = true;
    this.#elements.toggle.setAttribute("aria-expanded", "false");
    if (snapshot !== null) {
      this.update(snapshot);
    }
    this.#render();
  }

  get open(): boolean {
    return !this.#elements.panel.hidden;
  }

  toggle(): void {
    if (!this.#elements.panel.hidden) {
      this.close();
      return;
    }
    this.#onOpen();
    this.#elements.panel.hidden = false;
    this.#elements.toggle.setAttribute("aria-expanded", "true");
    this.#send((latest) => {
      const target = lootTarget(latest);
      return target ? { kind: "select-target", target } : null;
    });
    this.#elements.close.focus();
  }

  close(returnFocus = true): boolean {
    if (this.#elements.panel.hidden) {
      return false;
    }
    this.#elements.panel.hidden = true;
    this.#elements.toggle.setAttribute("aria-expanded", "false");
    if (returnFocus) {
      this.#elements.toggle.focus();
    }
    return true;
  }

  update(snapshot: ProjectionView): void {
    if (!this.#state.update(snapshot)) {
      return;
    }
    const units = snapshot.units;
    const target = snapshot.viewer.fight && snapshot.loot ? { kind: "creature" as const, id: snapshot.loot.creatureId } : snapshot.viewer.target;
    const found = target?.kind === "creature" ? units.indexOf(target) : -1;
    const corpse = found >= 0 && units.has(found, "dead") ? found : -1;
    this.#name = corpse >= 0 ? this.#catalog?.creatureTemplates.get(units.appearance(corpse))?.name ?? "Corpse loot" : "Corpse loot";
    this.#empty = snapshot.viewer.fight ? "Move within reach of a corpse with rewards." : "Select an owned corpse and move within reach.";
    if (snapshot.viewer.dead) {
      this.#empty = "You cannot loot while dead.";
    } else if (corpse >= 0 && units.has(corpse, "lootable")) {
      this.#empty = "Move closer to this corpse.";
    } else if (corpse >= 0) {
      this.#empty = "No rewards remain on this corpse.";
    }
    this.#render();
  }

  #render(): void {
    const { title, rewards, claim, feedback, copper } = this.#elements;
    const sheet = this.#state.sheet;
    let rewardText = this.#empty;
    if (sheet !== null) {
      rewardText = `${sheet.money} copper`;
      for (const [stack, suffix] of [[sheet.item, ""], [sheet.questItem, " (quest)"]] as const) {
        if (stack === null) {
          continue;
        }
        const item = this.#catalog?.items.get(stack.itemId);
        if (!item) {
          throw new Error("Projected loot item is missing from the content catalog.");
        }
        rewardText += ` · ${item.name} × ${stack.quantity}${suffix}`;
      }
    }
    for (const [element, text] of [[title, this.#name], [rewards, rewardText],
      [feedback, this.#state.feedback], [copper, `Copper: ${this.#state.copper}`]] as const) {
      if (element.textContent !== text) {
        element.textContent = text;
      }
    }
    claim.disabled = !this.#state.canClaim;
  }
}
