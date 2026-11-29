import { decodeScenery, sceneryExportParts, type SceneryExportHandle } from "../../../src/world/scenery";
import { exportHandle, fixtureExport } from "../scenery-fixture";

// The `scenery-decode` measurement (#1085): `web/tests/scenery.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. The fixture export's near terrain grid is resized to the
// scale point's samples; everything else stays the fixture's.

/** The fixture export with a `side` × `side` near terrain grid (all meadow, flat). */
function exportWithTerrain(side: number) {
  const samples = side * side;
  return fixtureExport({
    terrain: { originXz: [-1_600, -1_600], step: 400, columns: side, rows: side, heights: new Array<number>(samples).fill(0), biomes: new Array<number>(samples).fill(0) },
  });
}

/**
 * The JS objects and strings reachable from `root`: each object, array and typed array once (a typed array's samples
 * are not objects), each string value where it is held.
 */
function reachable(root: unknown): number {
  const seen = new Set<object>();
  const stack: unknown[] = [root];
  let strings = 0;
  while (stack.length > 0) {
    const value = stack.pop();
    if (typeof value === "string") { strings += 1; continue; }
    if (typeof value !== "object" || value === null || seen.has(value)) { continue; }
    seen.add(value);
    if (ArrayBuffer.isView(value)) { continue; }
    stack.push(...Object.values(value));
  }
  return seen.size + strings;
}

/**
 * Decodes an export whose near grid holds `side` × `side` samples: the objects it keeps, the handle reads it made and
 * the terrain samples (heights and biomes of both grids) it holds anywhere but in the export's own arrays.
 */
function decodeOnce(side: number): { objects: number; reads: number; copies: number } {
  const handle = exportHandle(exportWithTerrain(side));
  let reads = 0;
  const counted = new Proxy(handle, {
    get(target, key: keyof SceneryExportHandle) {
      const member = target[key];
      return (...args: never[]) => { if (key !== "free") { reads += 1; } return (member as (...args: never[]) => unknown)(...args); };
    },
  });
  const parts = sceneryExportParts(counted);
  const scenery = decodeScenery(parts);
  const copied = (held: ArrayLike<number>, exported: ArrayLike<number>) => held === exported ? 0 : held.length;
  const copies = copied(scenery.terrain.heights, parts.terrainHeights) + copied(scenery.terrain.biomes, parts.terrainBiomes)
    + copied(scenery.farTerrain.heights, parts.farTerrainHeights) + copied(scenery.farTerrain.biomes, parts.farTerrainBiomes);
  return { objects: reachable(scenery), reads, copies };
}

/**
 * The decode's work at `samples` near terrain samples (a square grid): the JS objects and strings the decoded scenery
 * holds, those per terrain sample beyond the smallest grid's (2 × 2), the terrain samples copied out of the export's
 * arrays and the export handle reads.
 */
export function sceneryDecodeWork(samples: number) {
  const side = Math.round(Math.sqrt(samples));
  if (side * side !== samples || side < 2) { throw new Error(`scenery-decode: ${samples} terrain samples are not a square grid`); }
  const smallest = decodeOnce(2);
  const measured = decodeOnce(side);
  const extra = measured.objects - smallest.objects;
  return {
    decodedObjects: measured.objects,
    objectsPerTerrainSample: samples === 4 ? 0 : extra / (samples - 4),
    terrainSampleCopies: measured.copies,
    exportReads: measured.reads,
  };
}
