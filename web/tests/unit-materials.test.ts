import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { mixerPosable, QuaterniusUnits } from "../src/world/units/quaternius-units";
import { request } from "./support/work/unit-pose";

// A changed look draws its new figure with the same shaders as the old one (#855). The old figure's materials outlive it
// by two updates, so three still holds their linked programs when the new figure first draws, instead of deleting and
// linking them again on the main thread for every hair, face or colour change in the creator.
describe("dropped unit materials", () => {
  /** A Ranger asset whose figures are one bone and one lit mesh. */
  function units(): QuaterniusUnits {
    const instantiate = () => {
      const model = new THREE.Group();
      const bone = new THREE.Bone();
      bone.name = "pelvis";
      model.add(bone);
      model.add(new THREE.Mesh(new THREE.BoxGeometry(0.4, 1.8, 0.3), new THREE.MeshStandardMaterial({ color: 0x806040 })));
      return mixerPosable(model, new Map([["Idle", new THREE.AnimationClip("Idle", 1, [])]]));
    };
    const asset = { clips: new Map([["Idle", 1]]), floor: 0, height: 1.8, centre: [0, 0] as [number, number], instantiate };
    return new QuaterniusUnits(() => "Idle", [["Ranger", asset]]);
  }
  const viewer = { headwear: "none" as const, hair: { style: "bald" as const, color: "brown" as const }, face: {} };

  /** The drawn unit's materials, each reporting when it is disposed. */
  function watched(presented: QuaterniusUnits, disposed: Set<THREE.Material>): THREE.Material[] {
    const materials: THREE.Material[] = [];
    presented.pickables()[0]!.object.traverse((object) => {
      if (object instanceof THREE.Mesh && object.userData.shadowOnly !== true && !Array.isArray(object.material)) { materials.push(object.material as THREE.Material); }
    });
    for (const material of materials) { material.addEventListener("dispose", () => disposed.add(material)); }
    return materials;
  }

  test("a dropped unit's materials are disposed two updates later", () => {
    const presented = units();
    const disposed = new Set<THREE.Material>();
    const own = (frame: number) => [{ ...request(0, true, frame), headwear: true }];
    presented.update(own(0), viewer);
    const old = watched(presented, disposed);
    expect(old.length).toBeGreaterThan(0);
    // Its look changes, which drops the figure: its replacement's first frames still find the programs.
    const capped = { ...viewer, headwear: "ranger-cap" as const };
    presented.update(own(1), capped);
    expect(disposed.size).toBe(0);
    presented.update(own(2), capped);
    expect(disposed.size).toBe(0);
    presented.update(own(3), capped);
    expect(disposed.size).toBe(old.length);
    expect(old.every((material) => disposed.has(material))).toBe(true);
  });

  test("a unit that left keeps its materials until its kept figure is dropped, and two updates more", () => {
    const presented = units();
    const disposed = new Set<THREE.Material>();
    presented.update([request(0, true, 0)], viewer);
    const old = watched(presented, disposed);
    // Twelve figures are kept: unit 0's is dropped when the thirteenth leaves, as unit 13 comes.
    for (let index = 1; index <= 14; index += 1) {
      presented.update([request(index, true, index)], viewer);
      expect(disposed.size).toBe(0);
    }
    presented.update([request(14, true, 15)], viewer);
    expect(disposed.size).toBe(old.length);
    expect(old.every((material) => disposed.has(material))).toBe(true);
  });

  test("clearing disposes every material at once", () => {
    const presented = units();
    const disposed = new Set<THREE.Material>();
    presented.update([request(0, true, 0)], viewer);
    const old = watched(presented, disposed);
    presented.update([], viewer);
    presented.update([request(1, true, 1)], viewer);
    const current = watched(presented, disposed);
    presented.clear();
    expect(disposed.size).toBe(old.length + current.length);
  });
});
