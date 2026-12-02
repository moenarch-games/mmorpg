import * as THREE from "three";
import { levelGeometries, selectFigureLevels, type LevelledFigure } from "../../../src/world/units/merged-unit";

// The `figure-levels` measurement (#1436): `web/tests/figure-levels.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. Approved figures pick their level of detail each frame by
// camera distance (`selectFigureLevels`, as `QuaterniusUnits.selectLevels` does): one call to the shared rule a frame
// for the whole crowd, and a figure whose level holds swaps no geometry.

/** A levelled mesh: `triangles` at LOD0 over its own vertices, half and a fifth of them at its coarser levels. */
function levelled(triangles: number): THREE.Mesh {
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(new Float32Array(triangles * 9), 3));
  const lod0 = Uint32Array.from({ length: triangles * 3 }, (_, i) => i);
  geometry.setIndex(new THREE.BufferAttribute(lod0, 1));
  const mesh = new THREE.Mesh(geometry);
  mesh.userData.levels = levelGeometries(geometry, [lod0.slice(0, Math.floor(triangles / 2) * 3), lod0.slice(0, Math.floor(triangles / 5) * 3)]);
  return mesh;
}

/** The approved rule's switches (15 m and 35 m on the 50° camera) without hysteresis, as a stand-in for the wasm call. */
function choose(distances: Float64Array): Uint8Array {
  return Uint8Array.from(distances, (distance) => (distance >= 35 ? 2 : distance >= 15 ? 1 : 0));
}

/**
 * `figures` approved figures (two levelled meshes each) standing one metre apart in a row from 2 m to beyond 35 m of the
 * camera: the work of the first frame, of a still one after it and of one with the camera moved 10 m back.
 */
export function figureLevelFrames(figures: number): { calls: number; triangles: number; stillSwaps: number; movedSwaps: number } {
  const crowd: LevelledFigure[] = Array.from({ length: figures }, (_, i) => {
    const root = new THREE.Group();
    root.position.set(0, 0, 2 + (i * 40) / Math.max(figures - 1, 1));
    return { root, lods: [levelled(120), levelled(60)], level: 255 };
  });
  const eye = new THREE.Vector3(0, 0.9, 0);
  const fov = THREE.MathUtils.degToRad(50);
  const first = selectFigureLevels(crowd, eye, fov, 1, choose);
  const still = selectFigureLevels(crowd, eye, fov, 1, choose);
  const moved = selectFigureLevels(crowd, eye.set(0, 0.9, -10), fov, 1, choose);
  return { calls: Math.max(first.calls, still.calls, moved.calls), triangles: first.triangles, stillSwaps: still.swaps, movedSwaps: moved.swaps };
}
