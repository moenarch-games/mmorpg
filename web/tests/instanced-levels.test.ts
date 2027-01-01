import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { LitMaterial } from "@moritzbrantner/three-lighting";
import { InstancedLevels } from "../src/world/instanced-levels";
import { kitRestFrames, restingKit } from "./support/work/kit-rest-frames";

// The `kit-rest-frames` budget (#1113, `.performance/contract.json`): a kit's levels are drawn empty on the frame it
// arrives, so their programs compile then; after that frame an empty level is hidden even while the selection holds,
// or every pass would set up a draw of it that draws nothing. `support/work/kit-rest-frames.ts` measures it;
// `scripts/work-evidence.ts` emits the same measurement.
const drawn = (meshes: THREE.InstancedMesh[]) => meshes.filter((mesh) => mesh.visible).map((mesh) => `${mesh.name}:${mesh.count}`);

describe("kit-rest-frames", () => {
  test("a kit at rest draws its drawn level only, however many levels it holds", () => {
    for (const levels of [2, 4, 8]) {
      expect(kitRestFrames(levels, 16)).toEqual({ emptyMeshes: 0, drawnMeshes: 1 });
    }
  });

  test("the warm selection's empty levels are hidden on the next frame whose selection is unchanged", () => {
    const { instanced, meshes } = restingKit(2);
    // Both placements at level 0: level 1 and the fading meshes are drawn empty for the arrival frame only.
    instanced.apply(new Float32Array([0, 0, 1, 1, 0, 1]));
    expect(drawn(meshes)).toEqual(["rock#0:2", "rock#0.fading:0", "rock#0:0", "rock#0.fading:0"]);
    instanced.settle();
    expect(drawn(meshes)).toEqual(["rock#0:2"]);
  });

  test("a kit with nothing in reach draws its levels empty for one frame, then hides them", () => {
    const { instanced, meshes } = restingKit(2);
    instanced.settle();
    expect(drawn(meshes)).toHaveLength(4);
    instanced.settle();
    expect(drawn(meshes)).toEqual([]);
    // A later selection is not warm again: its empty levels stay hidden at once.
    instanced.apply(new Float32Array([1, 1, 1]));
    expect(drawn(meshes)).toEqual(["rock#0:1"]);
  });
});

test("levels built in pieces are the ones built at once", async () => {
  const level = (size: number) => new THREE.Group().add(
    new THREE.Mesh(new THREE.BoxGeometry(size, size, size).translate(1, 0, 0), new LitMaterial()),
    new THREE.Mesh(new THREE.SphereGeometry(size, 4, 3), new LitMaterial()),
  );
  const levels = [[level(2), level(1)], [level(3)]];
  const placements = [0, 4].map((x, index) => ({ key: index === 0 ? "rock" : "tree", matrix: new THREE.Matrix4().makeTranslation(x, 0, 0).toArray() }));
  const drawn = (instanced: InstancedLevels) => {
    instanced.apply(new Float32Array([0, 1, 1, 1, 0, 0.5]));
    return (instanced.root.children as THREE.InstancedMesh[]).map((mesh) => ({
      name: mesh.name, count: mesh.count, visible: mesh.visible,
      matrices: [...mesh.instanceMatrix.array], positions: [...mesh.geometry.getAttribute("position")!.array],
    }));
  };
  const pieces = drawn(await InstancedLevels.inPieces("kit", ["rock", "tree"], levels, placements));
  expect(pieces).toHaveLength(12);
  expect(pieces).toEqual(drawn(new InstancedLevels("kit", ["rock", "tree"], levels, placements)));
});
