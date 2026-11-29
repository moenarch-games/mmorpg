import { expect, test } from "bun:test";
import { ProjectionDecoder, UnitRecords, type EntityState } from "../src/replication";
import { entitiesOf, NO_FLAGS, playerEntity, testSnapshot } from "./support/snapshots";
import { pageFrameObjects } from "./support/work/page-frame";
import { encodeSnapshot } from "./support/wire";

// The `page-frame` operation of `.performance/contract.json` (#1084): the JS objects one ingested projection
// materialises for the page do not grow with its units. `support/work/page-frame.ts` measures it;
// `scripts/work-evidence.ts` emits the same measurement.
test("a tick's page view materialises as many objects with 28 units as with 4", () => {
  const few = pageFrameObjects(4);
  // The byte budget of one projection holds about 30 such units; the zone sends the nearest.
  for (const units of [8, 16, 28]) {
    const many = pageFrameObjects(units);
    expect(many.pageObjects).toBe(few.pageObjects);
    expect(many.pageObjects).toBeLessThanOrEqual(20);
    expect(many.unitWords).toBe(units * 15);
    // The complete projection object, what every tick materialised before #1084, grows with every unit.
    expect(many.completeObjects).toBeGreaterThan(few.completeObjects + (units - 4) * 3);
  }
});

test("each packed unit reads back as the record the zone projected", () => {
  // Weapons, loads, wolf form and traversal are only a player's; a corpse is only lootable.
  const fighter: EntityState = {
    kind: "creature", entityId: 0xffff_fff0, appearance: 0xffff_ff00, position: [-123_456, 789, 2_000_000], velocity: [-128, 0, 127],
    facing: 65_535, level: 60, healthPercent: 1,
    flags: { ...NO_FLAGS, inCombat: true, hostile: true, attackable: true, tappedByOther: true, evading: true, targetsViewer: true },
  };
  const corpse: EntityState = { ...playerEntity(9, [80, 90, 0]), kind: "creature", healthPercent: 0, flags: { ...NO_FLAGS, dead: true, lootable: true } };
  // A classed player draws its weapon (appearance 1 + class × 2 + sex).
  const viewer: EntityState = { ...playerEntity(1, [0, 90, 0]), appearance: 1,
    flags: { ...NO_FLAGS, weaponDrawn: true, shapeshifted: true, weapon: "two-handed", greatWeapon: "greatsword", load: "water_jug", traversal: "rolling" } };
  const resident: EntityState = { ...playerEntity(7, [40, 90, -40]), kind: "npc", flags: { ...NO_FLAGS, posture: "hauling" } };
  const entities = [viewer, fighter, corpse, resident];
  const view = new ProjectionDecoder().decode(encodeSnapshot(testSnapshot({ zoneId: 1, contentRevision: 7n, viewerId: 1, tick: 3n,
    acknowledgedSequence: 0, entities })));
  const units = view.units;
  expect(units.count).toBe(4);
  expect(entitiesOf(view)).toEqual(entities);
  // The page's own readers agree with the whole record (the TypeScript mirror of the Rust layout).
  entities.forEach((entity, index) => {
    expect([units.kind(index), units.id(index), units.appearance(index)]).toEqual([entity.kind, entity.entityId, entity.appearance]);
    expect(units.position(index)).toEqual(entity.position);
    expect([units.vx(index), units.vy(index), units.vz(index)]).toEqual(entity.velocity);
    expect([units.facing(index), units.level(index), units.healthPercent(index)]).toEqual([entity.facing, entity.level, entity.healthPercent]);
    for (const flag of ["dead", "inCombat", "weaponDrawn", "shapeshifted", "hostile", "attackable", "tappedByOther", "evading", "targetsViewer", "lootable"] as const) {
      expect(units.has(index, flag)).toBe(entity.flags[flag] ?? false);
    }
  });
  expect(units.find("creature", 0xffff_fff0)).toBe(1);
  expect(units.indexOf({ kind: "npc", id: 7 })).toBe(3);
  expect(units.find("player", 7)).toBe(-1);
  // A stand-in packs exactly like an ingest.
  expect(entitiesOf({ ...view, units: UnitRecords.of(entities) })).toEqual(entities);
});
