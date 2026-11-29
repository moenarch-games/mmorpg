import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { onceAcrossPasses } from "../src/world/lighting";
import { ITEM_NODES, figure, heldItemFrames, pose, showInTurn } from "./support/work/unit-held-items";

// The `unit-held-items` budget (#1113, `.performance/contract.json`): the frame's matrix walk recomputes the items a
// figure shows, not the hidden ones it carries. `support/work/unit-held-items.ts` measures it; `scripts/work-evidence.ts`
// emits the same measurement.
describe("unit-held-items", () => {
  test("a warm frame's walk follows the shown items, not the carried ones", () => {
    for (const carried of [4, 16, 64]) {
      const work = heldItemFrames(carried, 1, 16);
      expect({ recomputed: work.recomputed, hidden: work.hidden }).toEqual({ recomputed: ITEM_NODES, hidden: 0 });
    }
    expect([0, 1, 2, 4].map((shown) => heldItemFrames(16, shown, 16).recomputed)).toEqual([0, 1, 2, 4].map((shown) => shown * ITEM_NODES));
  });

  test("an item shown is drawn where its joint holds it in that frame, posed or not", () => {
    const scene = new THREE.Scene();
    scene.matrixAutoUpdate = false;
    const held = figure(3);
    scene.add(held.root);
    const reference = (index: number) => held.joints.at(-1)!.matrixWorld.clone().multiply(held.holders[index]!.matrix).multiply(held.items[index]!.matrix);
    showInTurn(held.holders, 1, 0);
    onceAcrossPasses(scene, () => {});
    expect(held.items[0]!.matrixWorld.elements).toEqual(reference(0).elements);
    // Posed while item 1 was hidden, then shown in a frame the joints hold still.
    pose(held, 0.7);
    onceAcrossPasses(scene, () => {});
    showInTurn(held.holders, 1, 1);
    onceAcrossPasses(scene, () => {});
    for (let element = 0; element < 16; element += 1) {
      expect(held.items[1]!.matrixWorld.elements[element]!).toBeCloseTo(reference(1).elements[element]!, 6);
    }
    // And the item hidden again keeps out of the walk while the figure moves on.
    pose(held, 1.2);
    showInTurn(held.holders, 1, 2);
    const before = held.items[1]!.matrixWorld.clone();
    onceAcrossPasses(scene, () => {});
    expect(held.items[1]!.matrixWorld.equals(before)).toBe(true);
    expect(held.items[2]!.matrixWorld.elements[13]).toBeCloseTo(reference(2).elements[13]!, 6);
  });
});
