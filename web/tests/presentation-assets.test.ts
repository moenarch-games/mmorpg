import { describe, expect, test } from "bun:test";
import { lightingTables } from "../src/world/lighting";

// #1573: the asset names and sun shadows the browser used to type out arrive from `mmorpg-presentation` unchanged.
describe("shared presentation assets", () => {
  test("the browser keeps three sun cascades over the native range", () => {
    const tables = lightingTables();
    expect(tables.emissiveNits).toBe(80);
    expect(tables.sunShadows).toEqual({
      numCascades: 3, minDistance: 0.2, firstCascadeFarBound: 12, maxDistance: 160, overlapProportion: 0.2, depthBias: 0.02, normalBias: 1.8,
    });
    expect(tables.cascadeUpdateIntervals).toEqual([1, 2, 2]);
    expect(tables.minCasterTexels).toBe(2);
  });
});
