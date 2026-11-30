import * as THREE from "three";
import { LitMaterial } from "@moritzbrantner/three-lighting";
import { InstancedLevels } from "../../../src/world/instanced-levels";

// The `kit-rest-frames` measurement (#1113): `web/tests/instanced-levels.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. A placed kit's levels are drawn empty on the frame it arrives
// (their programs compile then); a frame whose selection is unchanged calls `settle` instead of `apply`, as
// `PlacedKit.update` and `CompositionKit.update` do, and every pass sets up a draw of each visible mesh.

/** A kit of one entry with `levels` levels of one part each, and two placements. */
export function restingKit(levels: number): { instanced: InstancedLevels; meshes: THREE.InstancedMesh[] } {
  const level = () => new THREE.Group().add(new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new LitMaterial()));
  const placements = [0, 4].map((x) => ({ key: "rock", matrix: new THREE.Matrix4().makeTranslation(x, 0, 0).toArray(new Float32Array(16)) }));
  const instanced = new InstancedLevels("rest", ["rock"], [Array.from({ length: levels }, level)], placements);
  return { instanced, meshes: instanced.root.children as THREE.InstancedMesh[] };
}

/**
 * Two kits of `levels` levels at rest for `frames` frames after the one they arrived on: one whose first selection
 * draws both placements at the finest level, one with nothing in reach (no selection at all). The most visible meshes
 * any rest frame leaves without an instance (a draw set up for nothing), and the most that draw.
 */
export function kitRestFrames(levels: number, frames: number): { emptyMeshes: number; drawnMeshes: number } {
  const placed = restingKit(levels);
  const unreached = restingKit(levels);
  // The arrival frame: the first selection, warm, and the unreached kit's levels as constructed.
  placed.instanced.apply(new Float32Array([0, 0, 1, 1, 0, 1]));
  unreached.instanced.settle();
  let emptyMeshes = 0;
  let drawnMeshes = 0;
  for (let frame = 0; frame < frames; frame += 1) {
    let empty = 0;
    let drawn = 0;
    for (const kit of [placed, unreached]) {
      kit.instanced.settle();
      for (const mesh of kit.meshes) {
        if (!mesh.visible) { continue; }
        if (mesh.count === 0) { empty += 1; } else { drawn += 1; }
      }
    }
    emptyMeshes = Math.max(emptyMeshes, empty);
    drawnMeshes = Math.max(drawnMeshes, drawn);
  }
  return { emptyMeshes, drawnMeshes };
}
