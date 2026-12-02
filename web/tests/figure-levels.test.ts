import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { levelGeometries, mergeUnitMeshes } from "../src/world/units/merged-unit";
import { figureLevelFrames } from "./support/work/figure-levels";

// The `figure-levels` budget (#1436, `.performance/contract.json`): approved figures pick their level of detail in one
// call a frame whatever the crowd, and a still frame swaps no geometry. `support/work/figure-levels.ts` measures it;
// `scripts/work-evidence.ts` emits the same measurement.
describe("figure-levels", () => {
  test("one call a frame, triangles by distance, no swap while levels hold", () => {
    for (const figures of [8, 16, 32, 64]) {
      const work = figureLevelFrames(figures);
      expect({ figures, calls: work.calls, stillSwaps: work.stillSwaps }).toEqual({ figures, calls: 1, stillSwaps: 0 });
      // Every figure at LOD0 would draw 180 triangles; the farther ones draw their coarser levels.
      expect(work.triangles).toBeLessThan(figures * 180);
      expect(work.movedSwaps).toBeGreaterThan(0);
    }
  });

  test("a level shares its geometry's vertex attributes and morph targets: only the index differs", () => {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.BufferAttribute(new Float32Array(9), 3));
    geometry.morphAttributes.position = [new THREE.BufferAttribute(new Float32Array(9), 3)];
    geometry.setIndex([0, 1, 2]);
    const [lod0, lod1] = levelGeometries(geometry, [Uint32Array.of(2, 1, 0)]);
    expect(lod0).toBe(geometry);
    expect(lod1!.getAttribute("position")).toBe(geometry.getAttribute("position"));
    expect(lod1!.morphAttributes.position).toBe(geometry.morphAttributes.position);
    expect(Array.from(lod1!.index!.array)).toEqual([2, 1, 0]);
  });

  test("merging a unit keeps each source's levels over the merged vertices", () => {
    const skeleton = new THREE.Skeleton([new THREE.Bone()]);
    const mesh = (indices: number[], lower: Uint32Array[] | null) => {
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute("position", new THREE.BufferAttribute(new Float32Array(12), 3));
      geometry.setAttribute("normal", new THREE.BufferAttribute(new Float32Array(12), 3));
      geometry.setAttribute("skinIndex", new THREE.Uint16BufferAttribute(new Uint16Array(16), 4));
      geometry.setAttribute("skinWeight", new THREE.BufferAttribute(new Float32Array(16).fill(0.25), 4));
      geometry.setIndex(indices);
      if (lower) { geometry.userData.lodIndices = lower; }
      const skinned = new THREE.SkinnedMesh(geometry, new THREE.MeshStandardMaterial({ name: "skin" }));
      skinned.add(skeleton.bones[0]!);
      skinned.bind(skeleton);
      return skinned;
    };
    const model = new THREE.Group();
    // The head has levels (its second drops a triangle), the hands have none: they draw their full detail at both.
    model.add(mesh([0, 1, 2, 1, 2, 3], [Uint32Array.of(0, 1, 2)]), mesh([0, 1, 2], null));
    const merged = mergeUnitMeshes(model, new Set());
    const levels = merged.meshes[0]!.userData.levels as THREE.BufferGeometry[];
    expect(levels.length).toBe(2);
    expect(Array.from(levels[1]!.index!.array)).toEqual([0, 1, 2, 4, 5, 6]);
    expect(levels[1]!.getAttribute("position")).toBe(levels[0]!.getAttribute("position"));
  });
});
