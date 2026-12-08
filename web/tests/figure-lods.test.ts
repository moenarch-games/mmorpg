import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { boundLevels, FigureLevels, figureLevel, levelGeometry, mergedLevels, type FigureChain } from "../src/world/units/figure-lods";

// The dressed figures' levels of detail in the WebGL 2 client (#1735): one level per figure from its body's chain,
// drawn over shared attributes.
const chain: FigureChain = {
  radius: 1.3, centre: [0, 0.9, 0], minScreenSize: [0.19, 0.081, 0.04, 0], maxBias: [1.5, 2, 2, 2],
};

/** A two-triangle quad with levels: lod1 one triangle, lod2 none. */
function quad(): THREE.BufferGeometry {
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0]), 3));
  geometry.setIndex([0, 1, 2, 0, 2, 3]);
  geometry.userData.lodLevels = [Uint32Array.from([0, 1, 2]), new Uint32Array(0)];
  return geometry;
}

describe("figure levels of detail", () => {
  test("the chain picks finer levels close by and never lod0 on the low preset", () => {
    const size = (distance: number) => chain.radius / (distance * Math.tan(Math.PI / 6));
    expect(figureLevel(chain, size(3), 1)).toBe(0);
    expect(figureLevel(chain, size(20), 1)).toBe(1);
    expect(figureLevel(chain, size(40), 1)).toBe(2);
    expect(figureLevel(chain, size(500), 1)).toBe(3);
    // The low preset's bias is past lod0's tiers: it draws lod1 even at arm's length.
    expect(figureLevel(chain, size(1), 2)).toBe(1);
  });

  test("a level shares its geometry's attributes and draws its own index", () => {
    const geometry = quad();
    const lod1 = levelGeometry(geometry, 1);
    expect(levelGeometry(geometry, 0)).toBe(geometry);
    expect(lod1.getAttribute("position")).toBe(geometry.getAttribute("position"));
    expect(Array.from(lod1.index!.array)).toEqual([0, 1, 2]);
    expect(levelGeometry(geometry, 1)).toBe(lod1);
    // Left out at lod2: it draws nothing; past the levels it has, its coarsest.
    expect(levelGeometry(geometry, 2).index!.count).toBe(0);
    expect(levelGeometry(geometry, 3)).toBe(levelGeometry(geometry, 2));
  });

  test("merged parts offset each part's levels and keep a part without levels whole", () => {
    const plain = quad();
    plain.userData = {};
    const merged = mergedLevels([quad(), plain]);
    expect(merged.map((level) => Array.from(level))).toEqual([[0, 1, 2, 4, 5, 6, 4, 6, 7], [4, 5, 6, 4, 6, 7]]);
    expect(Array.from(boundLevels([Uint32Array.from([0, 1, 2])], true)[0]!)).toEqual([0, 2, 1]);
  });

  test("a figure switches its meshes together and only when its level changes", () => {
    const geometry = quad();
    const mesh = new THREE.Mesh(geometry);
    const figure = new FigureLevels(chain, [mesh]);
    const root = new THREE.Group();
    const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 1000);
    camera.position.set(0, 0.9, 3);
    figure.update(root, camera, 1);
    expect(mesh.geometry).toBe(geometry);
    camera.position.set(0, 0.9, 20);
    figure.update(root, camera, 1);
    expect(figure.level).toBe(1);
    const drawn = mesh.geometry;
    figure.update(root, camera, 1);
    expect(mesh.geometry).toBe(drawn);
    figure.reset();
    expect(mesh.geometry).toBe(geometry);
  });
});
