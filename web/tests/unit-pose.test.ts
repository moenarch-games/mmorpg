import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { request, standInUnits, unitPoseFrames } from "./support/work/unit-pose";

// The `unit-pose-frame` budget (#1089, `.performance/contract.json`): an imported unit looks its joints and sockets up
// once, allocates no matrices to pose, and a unit asking the pose it has poses nothing. `support/work/unit-pose.ts`
// measures it; `scripts/work-evidence.ts` emits the same measurement.
describe("unit-pose-frame", () => {
  test("a warm frame looks up no names, allocates no matrices and poses only the units that changed", () => {
    for (const [still, moving] of [[8, 0], [0, 8], [8, 8], [32, 8], [8, 32]] as const) {
      const work = unitPoseFrames(still, moving, 12);
      expect({ still, moving, lookups: work.lookups, matrices: work.matrices, poses: work.poses })
        .toEqual({ still, moving, lookups: 0, matrices: 0, poses: moving });
    }
  });

  test("the frame's placements move, show and hide held items; unplaced they ride as dressed", () => {
    const units = standInUnits();
    const viewer = { headwear: "none" as const, hair: { style: "bald" as const, color: "brown" as const }, face: {} };
    const joint = (name: string) => units.pickables()[0]!.object.getObjectByName(name)!;
    /** The item holders under joint `name`, shown or hidden. */
    const holders = (name: string, shown: boolean) => joint(name).children.filter((child) => child instanceof THREE.Group && child.visible === shown).length;
    // Sheathed: the sword on the hip, the shield taken to the upper arm where it was, the chore item shown in hand.
    units.update([request(0, false, 0)], viewer);
    expect([holders("pelvis", true), holders("upperarm_l", true), holders("hand_l", true)]).toEqual([1, 1, 0]);
    expect([holders("hand_r", true), holders("hand_r", false)]).toEqual([1, 0]);
    // Drawn: each back where it was dressed, the chore item hidden again.
    units.update([request(0, false, 1)], viewer);
    expect([holders("pelvis", true), holders("upperarm_l", true), holders("hand_l", true)]).toEqual([0, 0, 1]);
    expect([holders("hand_r", true), holders("hand_r", false)]).toEqual([1, 1]);
    // On a joint, a holder keeps where it was in the world when it moved (the crossbow's hand-off, #607).
    const shield = joint("hand_l").children.find((child) => child instanceof THREE.Group)!;
    const home = shield.matrix.clone();
    units.update([request(0, false, 2)], viewer);
    expect(shield.parent).toBe(joint("upperarm_l"));
    units.pickables()[0]!.object.updateMatrixWorld(true);
    const expected = joint("hand_l").matrixWorld.clone().multiply(home);
    shield.matrixWorld.elements.forEach((value, index) => { expect(value).toBeCloseTo(expected.elements[index]!, 6); });
  });

  test("a still unit keeps its pose; the same pose in new objects is the same pose", () => {
    const units = standInUnits();
    const viewer = { headwear: "none" as const, hair: { style: "bald" as const, color: "brown" as const }, face: {} };
    units.update([request(0, true, 0)], viewer);
    const before = units.pose("unit-0")!;
    units.update([request(0, true, 1)], viewer);
    expect(units.pose("unit-0")!.skeleton).toEqual(before.skeleton);
    expect(units.pose("unit-0")!.tint).toEqual([0.4, 0.4, 0.4]);
  });
});
