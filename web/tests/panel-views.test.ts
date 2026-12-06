import { expect, test } from "bun:test";
import { panelViews } from "../src/world/units/panel-views";
import { nextTabTarget } from "../src/world/units/targeting";
import { offerLimits, vendorSales } from "../src/world/units/vendor-state";
import { panelViewReadsPerProjection } from "./support/work/panel-views";
import { HEALTHY_VIEWER, playerEntity, testSnapshot } from "./support/snapshots";

// The `panel-views` operation of `.performance/contract.json` (#1280): one WASM read per projection, however many frames
// and panels show it. `support/work/panel-views.ts` measures it; `scripts/work-evidence.ts` emits the same measurement.
for (const frames of [1, 4, 16]) {
  test(`${frames} frames of a projection read its panel views once`, () => {
    expect(panelViewReadsPerProjection(frames)).toBe(1);
  });
}

test("a sale is the whole stack at the vendor's own price, worded by the shared item rules (#1280, #1558)", () => {
  const [sale] = vendorSales(3, [null, { itemId: 1, quantity: 3 }]);
  expect(sale).toEqual({ slot: 1, quantity: 3, value: 3, text: "Torn Fur × 3 · 3 copper", label: "Sell Torn Fur × 3 for 3 copper" });
});

test("limited offers name what is left and when they refill, worded by the shared item rules (#1589)", () => {
  // Trader Maren (NPC 42) sells five smoked eels per character an hour (#1655); her other two offers are unlimited.
  const hour = 216_000n;
  const full = offerLimits(42, 0n, []);
  expect(full[0]).toEqual({ text: "Limit 5 per hour", available: true });
  expect(full.slice(1).every((row) => row.text === null && row.available)).toBe(true);
  const tick = hour - 12n * 3600n;
  const some = offerLimits(42, tick, [{ npc: 42, offer: 0, sold: 2, refillsAt: hour }]);
  expect(some[0]).toEqual({ text: "3 of 5 left for you · more in 12 min", available: true });
  const bought = offerLimits(42, tick, [{ npc: 42, offer: 0, sold: 5, refillsAt: hour }]);
  expect(bought[0]).toEqual({ text: "Limit reached · more in 12 min", available: false });
  expect(bought[1]).toEqual({ text: null, available: true });
  // The smith racks two of each great weapon every half hour for everyone.
  expect(offerLimits(43, tick, [{ npc: 43, offer: 1, sold: 2, refillsAt: hour }])[1]).toEqual({ text: "Sold out · restocks in 12 min", available: false });
});

test("depths loot rows count down rounding up and name the viewer's answer (#1280)", () => {
  const view = (tick: bigint) => testSnapshot({
    zoneId: 1, contentRevision: 7n, viewerId: 1, tick, acknowledgedSequence: 0, entities: [playerEntity(1, [0, 90, 0])],
    viewer: HEALTHY_VIEWER,
    depthsLoot: { runId: 9n, drops: [
      { drop: 0, itemId: 1, itemName: "Torn Fur", state: { kind: "rolling", deadline: 200n, answer: null, mayNeed: false } },
      { drop: 1, itemId: 1, itemName: "Torn Fur", state: { kind: "rolling", deadline: 200n, answer: "greed", mayNeed: true } },
    ] },
  });
  const loot = panelViews(view(139n)).depthsLoot!;
  expect(loot.runId).toBe(9n);
  expect(loot.rows.map((row) => row.line)).toEqual(["2 s", "You chose Greed. Waiting for the others…"]);
  expect(loot.rows[0]!.buttons.map((button) => [button.action, button.enabled])).toEqual([["need", false], ["greed", true], ["pass", true]]);
});

test("tab skips the dead and the unattackable and breaks distance ties by kind", () => {
  const unit = (kind: "player" | "creature", id: number, x: number, flags: { attackable: boolean; dead?: boolean }) =>
    ({ ...playerEntity(id, [x, 90, 0]), kind, flags: { ...playerEntity(id, [x, 90, 0]).flags, attackable: flags.attackable, dead: flags.dead ?? false } });
  const projection = testSnapshot({
    zoneId: 1, contentRevision: 7n, viewerId: 1, tick: 1n, acknowledgedSequence: 0,
    entities: [playerEntity(1, [0, 90, 0]), unit("creature", 5, 300, { attackable: true }), unit("player", 4, 300, { attackable: true }),
      unit("creature", 3, 50, { attackable: true, dead: true })],
  });
  expect(nextTabTarget(projection)).toEqual({ kind: "player", id: 4 });
});
