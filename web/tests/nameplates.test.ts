import { expect, test } from "bun:test";
import { wasm } from "../src/wasm";
import { playerEntity, testSnapshot } from "./support/snapshots";

// The nameplate rules are `mmorpg-client-model`'s (#1651) and tested there; these cover the browser's boundary to
// them: one view per shown unit for a projection, and one typed-array arrangement per frame.

const FLAGS = playerEntity(1, [0, 0, 0]).flags;

function projection() {
  const wolf = { ...playerEntity(7, [500, 90, 0]), kind: "creature" as const, level: 4, healthPercent: 62, flags: { ...FLAGS, hostile: true, attackable: true } };
  const keeper = { ...playerEntity(3, [-300, 90, 0]), kind: "npc" as const };
  const stranger = playerEntity(2, [0, 90, 400]);
  return testSnapshot({
    zoneId: 1, contentRevision: 7n, viewerId: 1, tick: 5n, acknowledgedSequence: 0,
    entities: [playerEntity(1, [0, 90, 0]), wolf, keeper, stranger],
  });
}

test("a projection's plates: the viewer has none, quest NPCs and enemies are notable, idle friends quiet", () => {
  const plates = new wasm.Nameplates();
  const snapshot = projection();
  snapshot.viewer = { ...snapshot.viewer, target: { kind: "creature", id: 7 } };
  const views = plates.observe(snapshot, Uint32Array.of(3));
  expect(views.map((view) => [view.entity.kind, view.emphasis, view.health ?? null])).toEqual([
    ["creature", "selected", 62],
    ["npc", "notable", null],
    ["player", "quiet", null],
  ]);
  expect(views[0]!.tone).toBe("hostile");
  expect(views[0]!.level).toBe(4);
  plates.setOptions("selected", 1);
  expect(plates.observe(snapshot, Uint32Array.of(3)).map((view) => view.entity.kind)).toEqual(["creature"]);
});

test("one frame's arrangement answers index, place, opacity, scale and body per plate", () => {
  const plates = new wasm.Nameplates();
  plates.observe(projection(), new Uint32Array());
  // The wolf and the keeper on one spot; the stranger's unit is not drawn this frame.
  const placed = plates.arrange(Float32Array.of(400, 300, 8, 400, 300, 9, Number.NaN, Number.NaN, Number.NaN), 1280, 720);
  expect(placed.length).toBe(12);
  expect([placed[0], placed[6]]).toEqual([0, 1]);
  // The farther plate moved up to clear the nearer one.
  expect(placed[8]!).toBeLessThan(placed[2]!);
  expect(plates.overlapTests()).toBeGreaterThan(0);
});
