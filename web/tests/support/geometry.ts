import { expect } from "bun:test";

type Point = readonly [number, number, number];
export type IndexedMesh = { positions: readonly Point[]; normals?: readonly Point[]; indices: readonly number[] };

/** Asserts what the renderer requires of an indexed mesh, plus unit normals and finite values. */
export function expectValidMesh(mesh: IndexedMesh, label = "mesh"): void {
  expect(mesh.positions.length, label).toBeGreaterThan(0);
  expect(mesh.indices.length % 3, label).toBe(0);
  expect(mesh.indices.length, label).toBeGreaterThan(0);
  for (const index of mesh.indices) {
    if (!Number.isSafeInteger(index) || index < 0 || index >= mesh.positions.length) {
      throw new Error(`${label}: index ${index} is out of bounds for ${mesh.positions.length} positions`);
    }
  }
  for (const position of mesh.positions) {
    if (position.length !== 3 || !position.every(Number.isFinite)) {
      throw new Error(`${label}: position ${position.join(",")} is not finite`);
    }
  }
  if (mesh.normals) {
    expect(mesh.normals.length, label).toBe(mesh.positions.length);
    for (const normal of mesh.normals) {
      const length = Math.hypot(...normal);
      if (!normal.every(Number.isFinite) || Math.abs(length - 1) > 1e-6) {
        throw new Error(`${label}: normal ${normal.join(",")} is not a unit vector`);
      }
    }
  }
}
