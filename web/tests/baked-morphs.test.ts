import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { levelGeometry } from "../src/world/units/figure-lods";
import { mergeUnitMeshes, releaseUnit } from "../src/world/units/merged-unit";

describe("morphs of meshes that stay their own draw", () => {
  /** A head drawn alone: two relative morph targets and one level of detail. */
  const source = (() => {
    const geometry = new THREE.BoxGeometry(0.2, 0.2, 0.2);
    const count = geometry.getAttribute("position").count;
    const target = (x: number, y: number) => new THREE.BufferAttribute(Float32Array.from({ length: count * 3 }, (_, i) => [x, y, 0][i % 3]!), 3);
    geometry.morphAttributes.position = [target(1, 0), target(0, 1)];
    geometry.morphAttributes.normal = [target(0.5, 0), target(0, 0.5)];
    geometry.morphTargetsRelative = true;
    geometry.userData.lodLevels = [Uint32Array.of(0, 1, 2)];
    return geometry;
  })();
  const figure = (weights: number[]) => {
    const model = new THREE.Group();
    const head = new THREE.Mesh(source, new THREE.MeshStandardMaterial());
    head.morphTargetInfluences = weights;
    model.add(head);
    return { model, head };
  };
  const vertices = (mesh: THREE.Mesh) => Array.from({ length: mesh.geometry.getAttribute("position").count }, (_, i) =>
    mesh.getVertexPosition(i, new THREE.Vector3()).toArray().map((value) => Number(value.toFixed(5))));

  test("they draw the same shape without morph targets, sharing the rest of their geometry", () => {
    const { model, head } = figure([0.25, 0.5]);
    const before = vertices(head);
    mergeUnitMeshes(model, new Set());
    expect(vertices(head)).toEqual(before);
    expect(head.geometry).not.toBe(source);
    expect(head.morphTargetInfluences).toBeUndefined();
    expect(head.geometry.getAttribute("normal").getX(0)).toBeCloseTo(source.getAttribute("normal").getX(0) + 0.125, 5);
    const level = levelGeometry(head.geometry, 1);
    for (const geometry of [head.geometry, level]) {
      expect(Object.keys(geometry.morphAttributes)).toEqual([]);
      expect(geometry.getAttribute("uv")).toBe(source.getAttribute("uv"));
    }
    expect(level.getAttribute("position")).toBe(head.geometry.getAttribute("position"));
    expect(Array.from(level.index!.array)).toEqual([0, 1, 2]);
  });

  test("figures of one look share the geometry, and the last to go frees it and not the source's buffers", () => {
    const [first, second, other] = [figure([1, 0]), figure([1, 0]), figure([0, 1])];
    const merged = [first, second, other].map(({ model }) => mergeUnitMeshes(model, new Set()));
    const shared = first.head.geometry;
    expect(second.head.geometry).toBe(shared);
    expect(other.head.geometry).not.toBe(shared);
    const freed: string[][] = [];
    shared.addEventListener("dispose", () => { freed.push(Object.keys(shared.attributes).sort()); });
    source.addEventListener("dispose", () => { throw new Error("the source is the bundle's"); });
    releaseUnit(first.model, merged[0]!);
    releaseUnit(first.model, merged[0]!);
    expect(freed).toEqual([]);
    releaseUnit(second.model, merged[1]!);
    // Three frees the buffers a disposed geometry still names.
    expect(freed).toEqual([["normal", "position"]]);
    const again = figure([1, 0]);
    mergeUnitMeshes(again.model, new Set());
    expect(again.head.geometry).not.toBe(shared);
  });
});
