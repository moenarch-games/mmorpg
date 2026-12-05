import type { WorldCommand } from "../../command-wire";
import type { InventorySlot, ProjectionView } from "../../replication";
import type { ContentCatalog, VendorOffer } from "../catalog";
import { zoneConstants } from "../../zone-constants";
import { wasm } from "../../wasm";
import type { BagState } from "./bag-state";
import { panelRefusal } from "./hud-texts";
import type { VendorSale } from "./panel-views";

/** What selling each occupied bag slot to vendor `npc` does at its own prices (`mmorpg-client-model`'s `items::sale`, #1280, #1558): always the whole stack; `value` is null where it does not buy. */
export function vendorSales(npc: number, slots: readonly (InventorySlot | null)[] | null): VendorSale[] {
  return slots ? wasm.vendorSales(npc, slots.map((stack) => stack && { itemId: stack.itemId, quantity: stack.quantity })) : [];
}

/** A limited offer's line (`null` when unlimited) and whether one more may be bought (#1589). */
export type OfferLimitRow = { text: string | null; available: boolean };

/**
 * Each offer of vendor `npc` as `mmorpg-client-model`'s `items::offer_limit_text` words its limit at `tick` from the
 * viewer's limit views (#1589), in offer order. The views travel on the records sheet; refill is read off the tick.
 */
export function offerLimits(npc: number, tick: bigint, views: ProjectionView["viewer"]["vendorLimits"]): OfferLimitRow[] {
  return wasm.vendorOfferLimits(npc, tick, views ?? []);
}

/** The nearest projected vendor NPC and whether it looks within the zone's vendor reach (a hint; the zone decides). */
export type NearbyVendor = { npc: number; name: string; inReach: boolean; offers: readonly VendorOffer[] };

/** Honors explicit NPC selection; otherwise chooses the nearest vendor. The zone checks reach. */
export function nearestVendor(snapshot: ProjectionView, catalog: ContentCatalog): NearbyVendor | null {
  const units = snapshot.units;
  if (units.count === 0) {
    return null;
  }
  let nearest: { npc: number; distance: number } | null = null;
  const selected = snapshot.viewer.target;
  for (let index = 0; index < units.count; index += 1) {
    const npc = units.id(index);
    if (units.kind(index) !== "npc" || !catalog.vendors.has(npc)) {
      continue;
    }
    if (selected?.kind === "npc" && selected.id !== npc) {
      continue;
    }
    const distance = Math.hypot(units.x(index) - units.x(0), units.z(index) - units.z(0));
    if (nearest === null || distance < nearest.distance || (distance === nearest.distance && npc < nearest.npc)) {
      nearest = { npc, distance };
    }
  }
  if (nearest === null) {
    return null;
  }
  const vendor = catalog.vendors.get(nearest.npc);
  return {
    npc: nearest.npc,
    name: catalog.npcs.get(nearest.npc)?.name ?? "Vendor",
    // Projected NPC feet stand on y = 0 while the viewer's record is its body centre, so compare XZ only.
    inReach: nearest.distance <= zoneConstants().vendorReachUnits,
    offers: vendor?.offers ?? [],
  };
}

/** The trade, its vendor, the bag revision when it was sent and the sequence the source assigned it. */
type PendingTrade = { kind: "buy" | "sell"; npc: number; revision: bigint; sequence: number | null };

/**
 * Trade intents over the shared received bag cache. Nothing is predicted: bag and copper change only
 * with the zone's next sheet, and one trade waits for its answer before the next is offered.
 */
export class VendorState {
  #tick = -1n;
  #copper = 0;
  #dead = false;
  #feedback = "";
  #pending: PendingTrade | null = null;

  get copper(): number { return this.#copper; }
  get feedback(): string { return this.#feedback; }
  get pending(): boolean { return this.#pending !== null; }

  reset(): void {
    this.#tick = -1n;
    this.#copper = 0;
    this.#dead = false;
    this.#feedback = "";
    this.#pending = null;
  }

  /** Takes a projection the bag cache already accepted (same identity, newer tick). */
  update(snapshot: ProjectionView, bag: BagState): void {
    if (snapshot.tick <= this.#tick) {
      return;
    }
    this.#tick = snapshot.tick;
    this.#copper = snapshot.viewer.copper;
    this.#dead = snapshot.viewer.dead;
    const pending = this.#pending;
    if (pending === null) {
      return;
    }
    // A sheet past the sent revision confirms the trade, whatever uncorrelated feedback arrives with it.
    if (bag.ready && bag.revision > pending.revision) {
      this.#feedback = pending.kind === "buy" ? "Purchased." : "Sold.";
      this.#pending = null;
      return;
    }
    for (const event of snapshot.feedback) {
      if (event.kind !== "error") {
        continue;
      }
      const answers = event.target === null
        ? event.code === "too-many-intents" || event.code === "you-are-dead"
        : event.target.kind === "npc" && event.target.id === pending.npc;
      if (!answers) {
        continue;
      }
      this.#feedback = panelRefusal(event.code, "vendor") ?? "That trade was refused.";
      this.#pending = null;
      return;
    }
    if (pending.sequence !== null && snapshot.acknowledgedSequence >= pending.sequence &&
        snapshot.inventoryRevision === pending.revision) {
      // Events are lossy: a trade whose own sequence was acknowledged with the bag unchanged was refused.
      this.#feedback = "The vendor did not trade. Your items are unchanged.";
      this.#pending = null;
    }
  }

  /** Whether a trade with `vendor` may be offered now. */
  canTrade(vendor: NearbyVendor | null, bag: BagState): boolean {
    // Any pending bag intent could change the slots a trade names, so trades wait for its answer.
    return vendor !== null && vendor.inReach && !this.#dead && this.#pending === null && bag.canMove && !bag.pending;
  }

  buy(vendor: NearbyVendor | null, offer: number, bag: BagState): WorldCommand | null {
    const price = vendor?.offers[offer]?.price;
    if (!vendor || price === undefined || !this.canTrade(vendor, bag) || price > this.#copper) {
      return null;
    }
    this.#send("buy", vendor.npc, bag, "Buying…");
    return { kind: "buy-item", npc: vendor.npc, offer, quantity: 1 };
  }

  /** Sells the stack in `bagSlot` as the shared sale rule does: the whole stack. */
  sell(vendor: NearbyVendor | null, bagSlot: number, bag: BagState): WorldCommand | null {
    const stack = bag.slots?.[bagSlot];
    if (!vendor || !stack || !this.canTrade(vendor, bag)) {
      return null;
    }
    const [sale] = vendorSales(vendor.npc, [stack]);
    if (!sale || sale.value === null) {
      return null;
    }
    this.#send("sell", vendor.npc, bag, "Selling…");
    return { kind: "sell-item", npc: vendor.npc, bagSlot, quantity: sale.quantity };
  }

  /** Records the sequence the pending trade was sent under; `null` means the source dropped it. */
  sent(sequence: number | null): void {
    const pending = this.#pending;
    if (pending === null) {
      return;
    }
    if (sequence === null) {
      this.#feedback = "That trade was not sent. Your items are unchanged.";
      this.#pending = null;
      return;
    }
    pending.sequence = sequence;
  }

  #send(kind: PendingTrade["kind"], npc: number, bag: BagState, feedback: string): void {
    this.#pending = { kind, npc, revision: bag.revision, sequence: null };
    this.#feedback = feedback;
  }
}
