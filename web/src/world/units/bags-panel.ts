import type { WorldCommand } from "../../command-wire";
import type { ProjectionView } from "../../replication";
import type { ContentCatalog } from "../catalog";
import { BagState } from "./bag-state";
import { PanelWindow } from "./panel-window";
import { setText } from "../../dom";
export type BagsElements = {
  panel: HTMLElement;
  toggle: HTMLButtonElement;
  close: HTMLButtonElement;
  slots: HTMLElement;
  quantity: HTMLInputElement;
  /** Offers EquipItem for a selected stack whose catalog item has an equipment slot. */
  equip: HTMLButtonElement;
  selection: HTMLElement;
  status: HTMLElement;
  feedback: HTMLElement;
};

/** DOM controls send bounded intent; only received self sheets draw stacks. */
export class BagsPanel extends PanelWindow {
  readonly #state = new BagState();
  readonly #elements: BagsElements;
  readonly #buttons: HTMLButtonElement[];
  readonly #send: (command: WorldCommand, onSent: (sequence: number | null) => void) => void;
  #catalog: ContentCatalog | null = null;
  #selected: number | null = null;

  constructor(elements: BagsElements, send: (command: WorldCommand, onSent: (sequence: number | null) => void) => void) {
    super(elements);
    this.#elements = elements;
    this.#send = send;
    this.#buttons = Array.from({ length: 16 }, (_, slot) => {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "bag-slot";
      button.addEventListener("click", () => this.#click(slot));
      elements.slots.append(button);
      return button;
    });
    elements.equip.addEventListener("click", () => {
      const command = this.#selected === null ? null : this.#state.equip(this.#selected);
      if (command) {
        this.#send(command, (sequence) => this.#state.sent(sequence));
        this.#selected = null;
      }
      this.#render();
    });
    this.reset();
  }

  load(catalog: ContentCatalog): void { this.#catalog = catalog; }

  /** The received bag, equipment and stat cache this panel keeps current. */
  get state(): BagState { return this.#state; }

  reset(snapshot: ProjectionView | null = null): void {
    this.#state.reset(snapshot);
    this.#selected = null;
    this.close(false);
    if (snapshot) {
      this.#state.update(snapshot);
    }
    this.#render();
  }

  update(snapshot: ProjectionView): void {
    const revision = this.#state.revision;
    if (!this.#state.update(snapshot)) {
      return;
    }
    if (revision !== this.#state.revision || !this.#state.canMoveItems) {
      this.#selected = null;
    }
    this.#render();
  }

  #click(slot: number): void {
    if (!this.#state.canMoveItems) {
      return;
    }
    if (this.#selected === slot) {
      this.#selected = null;
    } else if (this.#selected === null) {
      const stack = this.#state.slots?.[slot];
      if (!stack) {
        return;
      }
      this.#selected = slot;
      this.#elements.quantity.value = String(stack.quantity);
      this.#elements.quantity.max = String(stack.quantity);
    } else {
      const command = this.#state.move(this.#selected, slot, this.#elements.quantity.valueAsNumber);
      if (command) {
        this.#send(command, (sequence) => this.#state.sent(sequence));
        this.#selected = null;
      } else {
        this.#elements.quantity.reportValidity();
      }
    }
    this.#render();
  }

  #render(): void {
    const { status, feedback, selection, quantity, equip } = this.#elements;
    setText(status, this.#state.status);
    setText(feedback, this.#state.feedback);
    quantity.disabled = this.#selected === null || !this.#state.canMoveItems;
    const selectedStack = this.#selected === null ? null : this.#state.slots?.[this.#selected];
    const selectedItem = selectedStack ? this.#catalog?.items.get(selectedStack.itemId) : null;
    // A find names its quality, trait and source beside the move hint (#918).
    const detail = selectedItem?.find ? ` ${selectedItem.name}: ${selectedItem.detail}.` : "";
    const hint = this.#selected === null ? "Choose an occupied slot." : `Move from slot ${this.#selected + 1}. Choose a quantity and destination.${detail}`;
    setText(selection, hint);
    equip.hidden = !selectedItem?.slot;
    equip.disabled = !this.#state.canChangeEquipment;
    setText(equip, selectedItem?.slot ? `Equip ${selectedItem.name}` : "Equip");
    for (const [slot, button] of this.#buttons.entries()) {
      const stack = this.#state.slots?.[slot];
      const item = stack ? this.#catalog?.items.get(stack.itemId) : null;
      if (stack && !item) {
        throw new Error("Projected item is missing from the content catalog.");
      }
      let content = this.#state.slots ? "Empty" : "Waiting";
      if (stack) {
        content = `${item?.name} × ${stack.quantity}`;
      }
      setText(button, `Slot ${slot + 1} · ${content}`);
      const stats = item?.detail ?? "";
      if (stats) {
        button.title = stats;
      } else {
        button.removeAttribute("title");
      }
      button.disabled = !this.#state.canMoveItems;
      button.setAttribute("aria-pressed", String(this.#selected === slot));
    }
  }
}
