import { expect, test } from "bun:test";
import { interactPrompt } from "../src/world/interaction";
import { HEALTHY_VIEWER, pageView, playerEntity, testSnapshot } from "./support/snapshots";

// The Interact prompt (#1649): the shared client model's line and cue through the real Wasm module.
test("the Interact prompt names the key, the action and the one unit it rings", () => {
  const far = 900_000;
  const base = { zoneId: 1, contentRevision: 5n, tick: 1n, acknowledgedSequence: 0, viewerId: 1 };
  const npc = { ...playerEntity(2, [far + 150, 90, far]), kind: "npc" as const };
  const viewer = playerEntity(1, [far, 90, far]);
  const talk = interactPrompt(pageView(testSnapshot({ ...base, entities: [viewer, npc] })), null, "F", "H");
  expect(talk?.line).toMatch(/^F — Talk/);
  expect(talk?.blocked).toBe(false);
  // [unit, kind npc, id 2, ready]
  expect(talk?.cue).toEqual([1, 2, 2, 0, 0, 0]);
  const drawn = interactPrompt(pageView(testSnapshot({ ...base, entities: [viewer, npc], viewer: { ...HEALTHY_VIEWER, weaponDrawn: true } })), null, "F", "H");
  expect(drawn?.line).toBe("H — Sheathe your weapon to interact");
  expect(drawn?.blocked).toBe(true);
  expect(drawn?.cue).toEqual([1, 2, 2, 1, 0, 0]);
  // Touch names no key; nothing in reach shows nothing.
  expect(interactPrompt(pageView(testSnapshot({ ...base, entities: [viewer, npc] })), null, undefined, undefined)?.line).toMatch(/^Talk/);
  expect(interactPrompt(pageView(testSnapshot({ ...base, entities: [viewer] })), null, "F", "H")).toBeNull();
});
