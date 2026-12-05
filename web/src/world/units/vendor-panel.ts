import type { WorldCommand } from "../../command-wire";
import type { ProjectionView } from "../../replication";
import type { ContentCatalog } from "../catalog";
import type { BagState } from "./bag-state";
import { nearestVendor, offerLimits, vendorSales, VendorState, type NearbyVendor, type OfferLimitRow } from "./vendor-state";
import type { VendorSale } from "./panel-views";

export type VendorElements = {
  panel: HTMLElement;
  toggle: HTMLButtonElement;
  close: HTMLButtonElement;
  title: HTMLElement;
  status: HTMLElement;
  offers: HTMLElement;
  sales: HTMLElement;
  feedback: HTMLElement;
};

function setText(element: HTMLElement, text: string): void {
  if (element.textContent !== text) {
    element.textContent = text;
  }
}

/** A list of rows, each a label and one action button, rebuilt only when its shape changes. */
class ActionList {
  readonly #root: HTMLElement;
  readonly #onAction: (index: number) => void;
  #rows: { text: HTMLElement; button: HTMLButtonElement }[] = [];

  constructor(root: HTMLElement, onAction: (index: number) => void) {
    this.#root = root;
    this.#onAction = onAction;
  }

  render(rows: readonly { key: number; text: string; action: string; label: string; enabled: boolean }[]): void {
    while (this.#rows.length > rows.length) {
      this.#rows.pop();
      this.#root.lastElementChild?.remove();
    }
    while (this.#rows.length < rows.length) {
      const row = document.createElement("li");
      const text = document.createElement("span");
      const button = document.createElement("button");
      button.type = "button";
      button.addEventListener("click", () => {
        const key = Number(button.dataset.key);
        if (Number.isInteger(key)) {
          this.#onAction(key);
        }
      });
      row.append(text, button);
      this.#root.append(row);
      this.#rows.push({ text, button });
    }
    for (const [index, row] of rows.entries()) {
      const element = this.#rows[index]!;
      setText(element.text, row.text);
      setText(element.button, row.action);
      element.button.dataset.key = String(row.key);
      element.button.setAttribute("aria-label", row.label);
      element.button.disabled = !row.enabled;
    }
  }
}

/** The vendor window: received stock, copper and bag only; the zone performs every trade. */
export class VendorPanel {
  readonly #state = new VendorState();
  readonly #elements: VendorElements;
  readonly #bag: BagState;
  readonly #send: (command: WorldCommand, onSent: (sequence: number | null) => void) => void;
  readonly #onOpen: () => void;
  readonly #offers: ActionList;
  readonly #sales: ActionList;
  #catalog: ContentCatalog | null = null;
  #vendor: NearbyVendor | null = null;
  #saleCache: { npc: number; slots: BagState["slots"]; sales: readonly VendorSale[] } | null = null;
  /** The open vendor's offer limits (#1589), read again only when its views or the minute change. */
  #limitCache: { key: string; rows: readonly OfferLimitRow[] } | null = null;
  #limits: readonly OfferLimitRow[] = [];

  constructor(elements: VendorElements, bag: BagState, send: (command: WorldCommand, onSent: (sequence: number | null) => void) => void, onOpen: () => void) {
    this.#elements = elements;
    this.#bag = bag;
    this.#send = send;
    this.#onOpen = onOpen;
    this.#offers = new ActionList(elements.offers, (offer) => this.#trade(this.#state.buy(this.#vendor, offer, this.#bag)));
    this.#sales = new ActionList(elements.sales, (slot) => this.#trade(this.#state.sell(this.#vendor, slot, this.#bag)));
    elements.toggle.addEventListener("click", () => this.toggle());
    elements.close.addEventListener("click", () => this.close());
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
    this.#state.reset();
    this.#vendor = null;
    this.#elements.panel.hidden = true;
    this.#elements.toggle.setAttribute("aria-expanded", "false");
    if (snapshot) {
      this.update(snapshot);
    }
    this.#render();
  }

  get open(): boolean {
    return !this.#elements.panel.hidden;
  }

  /** The vendor NPC the open window faces (#619), or null. */
  get npc(): number | null {
    return this.open ? (this.#vendor?.npc ?? null) : null;
  }

  toggle(): void {
    if (!this.#elements.panel.hidden) {
      this.close();
      return;
    }
    this.#onOpen();
    this.#elements.panel.hidden = false;
    this.#elements.toggle.setAttribute("aria-expanded", "true");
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

  /** Takes a projection the shared bag cache already accepted. */
  update(snapshot: ProjectionView): void {
    this.#state.update(snapshot, this.#bag);
    this.#vendor = this.#catalog ? nearestVendor(snapshot, this.#catalog) : null;
    this.#limits = this.#limitsOf(snapshot);
    this.#render();
  }

  #trade(command: WorldCommand | null): void {
    if (command) {
      this.#send(command, (sequence) => this.#state.sent(sequence));
    }
    this.#render();
  }

  #render(): void {
    const vendor = this.#vendor;
    const catalog = this.#catalog;
    setText(this.#elements.title, vendor?.name ?? "Vendor");
    let status = `Copper: ${this.#state.copper}`;
    if (!vendor) {
      status = `No vendor nearby. ${status}`;
    } else if (!vendor.inReach) {
      status = `Move within 5 m of ${vendor.name} to trade. ${status}`;
    } else if (!this.#bag.ready) {
      status = `Waiting for your bag… ${status}`;
    }
    setText(this.#elements.status, status);
    setText(this.#elements.feedback, this.#state.feedback);
    const canTrade = this.#state.canTrade(vendor, this.#bag);
    this.#offers.render((vendor?.offers ?? []).map((offer, index) => {
      // A limited offer (#1589) names what is left and when it refills, and waits once spent.
      const limit = this.#limits[index];
      const item = catalog?.items.get(offer.item);
      if (!item) {
        throw new Error("Vendor offer item is missing from the content catalog.");
      }
      // The row (with a smith's recipe's materials, #917) is `mmorpg-client-model`'s `items::offer_text` (#1280).
      return {
        key: index,
        text: limit?.text ? `${offer.text} — ${limit.text}` : offer.text,
        action: "Buy",
        label: `Buy ${item.name} for ${offer.price} copper`,
        enabled: canTrade && offer.price <= this.#state.copper && (limit?.available ?? true),
      };
    }));
    const sales = vendor ? this.#salesOf(vendor.npc, this.#bag) : [];
    this.#sales.render(sales.map((sale) => ({ key: sale.slot, text: sale.text, action: "Sell", label: sale.label, enabled: canTrade && sale.value !== null })));
  }

  /**
   * The open vendor's offer limits (#1589): one WASM read when the vendor, its limit views or the minute of the zone
   * clock change, none while the window is closed or the vendor sells without limit.
   */
  #limitsOf(snapshot: ProjectionView): readonly OfferLimitRow[] {
    const vendor = this.#vendor;
    if (!vendor || !this.open) {
      return [];
    }
    const views = snapshot.viewer.vendorLimits ?? [];
    const minute = snapshot.tick / 3600n;
    const key = `${vendor.npc}|${minute}|${views.map((view) => `${view.npc},${view.offer},${view.sold},${view.refillsAt}`).join(";")}`;
    if (this.#limitCache?.key !== key) {
      this.#limitCache = { key, rows: offerLimits(vendor.npc, snapshot.tick, views) };
    }
    return this.#limitCache.rows;
  }

  /** The bag's sales to `npc` at its own prices (`mmorpg-client-model`'s `items::sale`, #1280, #1558), read once per bag sheet and vendor. */
  #salesOf(npc: number, bag: BagState): readonly VendorSale[] {
    if (this.#saleCache?.slots !== bag.slots || this.#saleCache.npc !== npc) {
      for (const stack of bag.slots ?? []) {
        if (stack && !this.#catalog?.items.has(stack.itemId)) {
          throw new Error("Projected item is missing from the content catalog.");
        }
      }
      this.#saleCache = { npc, slots: bag.slots, sales: vendorSales(npc, bag.slots) };
    }
    return this.#saleCache.sales;
  }
}
