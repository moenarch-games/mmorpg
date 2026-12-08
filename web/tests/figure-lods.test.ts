import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { boundLevels, FigureLevels, figureLevel, levelGeometry, levelIndices, mergedLevels, type FigureChain } from "../src/world/units/figure-lods";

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

/** A binary glTF of `json` and its one buffer `bin`, so the loader reads no URI. */
function glb(json: object, bin: Uint8Array): ArrayBuffer {
  const pad = (bytes: Uint8Array, fill: number) => {
    const out = new Uint8Array(Math.ceil(bytes.length / 4) * 4).fill(fill);
    out.set(bytes);
    return out;
  };
  const text = pad(new TextEncoder().encode(JSON.stringify(json)), 0x20);
  const data = pad(bin, 0);
  const out = new ArrayBuffer(12 + 8 + text.length + 8 + data.length);
  const view = new DataView(out);
  view.setUint32(0, 0x46546c67, true);
  view.setUint32(4, 2, true);
  view.setUint32(8, out.byteLength, true);
  view.setUint32(12, text.length, true);
  view.setUint32(16, 0x4e4f534a, true);
  new Uint8Array(out, 20, text.length).set(text);
  view.setUint32(20 + text.length, data.length, true);
  view.setUint32(24 + text.length, 0x004e4942, true);
  new Uint8Array(out, 28 + text.length, data.length).set(data);
  return out;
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

  test("every level of a several-scene levels glTF finds its lod0 primitive (#1778)", async () => {
    // Two levels of one node over one shared buffer: lod1 two triangles, lod2 one, as asset-tooling publishes them.
    const indices = new Uint16Array([0, 1, 2, 0, 2, 3, 0, 1, 2]);
    const positions = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0]);
    // The positions start 4-byte aligned, past the 18 bytes of indices.
    const bytes = new Uint8Array(20 + positions.byteLength);
    bytes.set(new Uint8Array(indices.buffer), 0);
    bytes.set(new Uint8Array(positions.buffer), 20);
    const mesh = (offset: number, name: string) => ({
      name, extras: { lod0Primitives: [0] },
      primitives: [{ attributes: { POSITION: 0 }, indices: offset }],
    });
    const json = {
      asset: { version: "2.0" },
      buffers: [{ byteLength: bytes.length }],
      bufferViews: [
        { buffer: 0, byteOffset: 0, byteLength: 12 },
        { buffer: 0, byteOffset: 12, byteLength: 6 },
        { buffer: 0, byteOffset: 20, byteLength: positions.byteLength },
      ],
      accessors: [
        { bufferView: 2, componentType: 5126, count: 4, type: "VEC3", min: [0, 0, 0], max: [1, 1, 0] },
        { bufferView: 0, componentType: 5123, count: 6, type: "SCALAR" },
        { bufferView: 1, componentType: 5123, count: 3, type: "SCALAR" },
      ],
      meshes: [mesh(1, "Body.lod1"), mesh(2, "Body.lod2")],
      nodes: [{ name: "body.torso.lod1", mesh: 0 }, { name: "body.torso.lod2", mesh: 1 }],
      scenes: [{ name: "lod1", nodes: [0] }, { name: "lod2", nodes: [1] }],
      scene: 0,
    };
    const gltf = await new GLTFLoader().parseAsync(glb(json, bytes), "");
    const levels = await levelIndices(gltf);
    expect(levels.levels).toBe(2);
    expect(levels.of("body.torso", 0).map((level) => Array.from(level))).toEqual([[0, 1, 2, 0, 2, 3], [0, 1, 2]]);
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
