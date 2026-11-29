import { decodeSnapshot, ProjectionDecoder, UnitRecords, type EntityState, type ZoneEvent } from "../../../src/replication";
import { UNIT_WORDS } from "../../../src/unit-records";
import { NO_FLAGS, playerEntity, testSnapshot } from "../snapshots";
import { encodeSnapshot } from "../wire";

// The `page-frame` measurement (#1084): `web/tests/page-frame.test.ts` asserts its bounds and `web/scripts/work-evidence.ts`
// emits it as work evidence. Each ingested projection reaches the page as a slim view and its units as one packed
// `Int32Array`, so the JS objects one tick materialises stay the same however many units the viewer sees. Before #1084
// the page received the complete projection as nested objects: several per unit, event, chat line, projectile.

/** Projections one measurement ingests. */
export const TICKS = 4;

/** JS objects reachable from `value`: each object and array once; a typed array or a unit table is one object. */
export function objectsIn(value: unknown, seen = new Set<object>()): number {
  if (value === null || typeof value !== "object" || seen.has(value)) { return 0; }
  seen.add(value);
  // The packed records: their table and its one `Int32Array`.
  if (value instanceof UnitRecords) { return 2; }
  if (ArrayBuffer.isView(value)) { return 1; }
  let count = 1;
  for (const child of Object.values(value)) { count += objectsIn(child, seen); }
  return count;
}

/** A living creature `id` some way off. */
function creature(id: number): EntityState {
  return { ...playerEntity(id, [id * 40, 90, id * 25], [3, 0, -2], id * 512), kind: "creature", appearance: 1, level: 3,
    flags: { ...NO_FLAGS, hostile: id % 2 === 0, attackable: true, inCombat: id % 3 === 0 } };
}

/** The viewer's projection at `tick` with `units` units: the viewer and the creatures around it, and a few events. */
function projection(units: number, tick: number): Uint8Array {
  const events: ZoneEvent[] = [
    { kind: "miss", source: { kind: "player", id: 1 }, target: { kind: "creature", id: 2 } },
    { kind: "error", code: "out-of-range", target: { kind: "creature", id: 2 } },
  ];
  return encodeSnapshot(testSnapshot({ zoneId: 1, contentRevision: 7n, viewerId: 1, tick: BigInt(tick), acknowledgedSequence: 0,
    entities: [playerEntity(1, [tick * 10, 90, 0]), ...Array.from({ length: units - 1 }, (_, index) => creature(index + 2))], events }));
}

/**
 * `TICKS` projections of `units` units ingested by one session: the most JS objects one tick's page view materialised,
 * the objects the same projection makes as a complete page object (what each tick materialised before #1084), and the
 * words of the packed unit records.
 */
export function pageFrameObjects(units: number): { pageObjects: number; completeObjects: number; unitWords: number } {
  const decoder = new ProjectionDecoder();
  let pageObjects = 0;
  let unitWords = 0;
  for (let tick = 1; tick <= TICKS; tick += 1) {
    const view = decoder.decode(projection(units, tick));
    pageObjects = Math.max(pageObjects, objectsIn(view));
    unitWords = view.units.count * UNIT_WORDS;
  }
  return { pageObjects, completeObjects: objectsIn(decodeSnapshot(projection(units, TICKS))), unitWords };
}
