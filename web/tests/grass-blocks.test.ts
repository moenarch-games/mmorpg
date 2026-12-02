import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { Grass } from "../src/world/grass";
import { grassDraws } from "./support/work/grass-draws";

describe("grass draws by blocks of cells (#1420)", () => {
  test("a frame draws at most three meshes per four resident cells, whatever the clumps a cell (grass-draws)", () => {
    const counts = [16, 64, 256].map(grassDraws);
    for (const { cells, meshes, meshesPerHundredCells } of counts) {
      expect(cells).toBeGreaterThan(50);
      expect(meshesPerHundredCells).toBeLessThanOrEqual(75);
      expect(meshes).toBe(counts[0]!.meshes);
    }
  });

  test("a block's instances lie in rank order, so the drawn prefix holds every cell's own", () => {
    const clumps = (column: number, row: number) => {
      const out = new Float32Array(30 * 9);
      for (let index = 0; index < 30; index += 1) { out.set([column * 8 + (index % 6), 0, row * 8 + index / 6, 0, 0.75, 0.25, 0.6, 0.2, index % 3 === 0 ? 2 : 0], index * 9); }
      return out;
    };
    const grass = new Grass({ cellMetres: 8, cell: clumps }, "medium");
    try {
      for (let frame = 0; frame < 200; frame += 1) { grass.update([4, 1.7, 12], [4, 0, 4], frame / 60); }
      const meshes = grass.root.children.filter((child): child is THREE.InstancedMesh => child instanceof THREE.InstancedMesh);
      expect(meshes.length).toBeGreaterThan(0);
      for (const mesh of meshes) {
        const ranks = mesh.geometry.getAttribute("grassRank").array as Float32Array;
        for (let index = 1; index < ranks.length; index += 1) { expect(ranks[index]!).toBeGreaterThanOrEqual(ranks[index - 1]!); }
        expect(mesh.count).toBeLessThanOrEqual(ranks.length);
      }
      // A clump the dither would discard whole leaves the clip volume rather than rasterising.
      expect((meshes[0]!.material as THREE.ShaderMaterial).vertexShader).toContain("if (grassShown <= 0.0) { gl_Position = vec4(2.0, 2.0, 2.0, 1.0); }");
    } finally {
      grass.dispose();
    }
  });
});
