import { afterEach, expect, test } from "bun:test";
import { equipmentIndex } from "../src/world/units/equipment-models";

const realFetch = globalThis.fetch;
const realWindow = globalThis.window;
afterEach(() => {
  globalThis.fetch = realFetch;
  globalThis.window = realWindow;
});

test("one dropped download of the equipment index leaves every figure loadable", async () => {
  globalThis.window = { location: { href: "https://game.test/" } } as unknown as typeof globalThis.window;
  const index = { schema: "asset-downloads-v1", entries: [] };
  let asked = 0;
  globalThis.fetch = (async () => {
    asked += 1;
    if (asked === 1) { throw new TypeError("Failed to fetch"); }
    return Response.json(index);
  }) as unknown as typeof fetch;
  // Both Ranger figures ask at once and share the download.
  expect(await Promise.all([equipmentIndex(), equipmentIndex()])).toEqual([index, index]);
  expect(asked).toBe(2);
});
