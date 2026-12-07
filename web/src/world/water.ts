import * as THREE from "three";
import { WaterMaterial } from "@moritzbrantner/three-lighting";
import type { WaterSurface } from "./scenery-nodes";

/**
 * Greyhaven's streams and lakes (#1342) drawn with three-lighting's `WaterMaterial`, as the native client draws them
 * with render-engine's: the opaque bed, banks and stones show through by depth, deeper water darkens and reflects, and
 * the ripples move with the current at `Lighting.time`. The surfaces are built once with the static scene; one material
 * per distinct preset. Water casts no shadow and writes no depth (`Lighting` draws it in its own pass).
 */
export class WaterSurfaces {
  readonly root = new THREE.Group();
  readonly #materials = new Map<string, WaterMaterial>();
  readonly #geometries: THREE.BufferGeometry[] = [];

  constructor(surfaces: readonly WaterSurface[]) {
    this.root.name = "water-surfaces";
    this.root.matrixAutoUpdate = false;
    for (const surface of surfaces) {
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute("position", new THREE.BufferAttribute(surface.positions, 3));
      geometry.setAttribute("normal", new THREE.BufferAttribute(surface.normals, 3));
      if (surface.uvs) { geometry.setAttribute("uv", new THREE.BufferAttribute(surface.uvs, 2)); }
      if (surface.inputs) { geometry.setAttribute("color", new THREE.BufferAttribute(waterInputs(surface.inputs), 4)); }
      geometry.setIndex(new THREE.BufferAttribute(surface.indices, 1));
      geometry.computeBoundingSphere();
      this.#geometries.push(geometry);
      const key = JSON.stringify(surface.water);
      let material = this.#materials.get(key);
      if (!material) {
        material = new WaterMaterial(surface.water);
        material.name = `water:${surface.water.flowSpace ?? "world"}`;
        this.#materials.set(key, material);
      }
      const mesh = new THREE.Mesh(geometry, material);
      mesh.name = surface.id;
      mesh.matrixAutoUpdate = false;
      mesh.matrix.fromArray(surface.model);
      mesh.userData.notShadowCaster = true;
      this.root.add(mesh);
    }
    this.root.updateMatrixWorld(true);
  }

  /** How many surfaces are drawn. */
  get count(): number {
    return this.#geometries.length;
  }

  dispose(): void {
    for (const geometry of this.#geometries) { geometry.dispose(); }
    this.#geometries.length = 0;
    for (const material of this.#materials.values()) { material.dispose(); }
    this.#materials.clear();
    this.root.clear();
  }
}

/**
 * A stream's per-vertex inputs (#1530, two floats each: local current factor, foam allowed) as the `color` attribute
 * three-lighting's `WaterMaterial` reads with `vertexInputs` (render-engine#229): r and g the inputs, alpha 1 keeps the
 * preset's fallback depth.
 */
export function waterInputs(inputs: Float32Array): Float32Array {
  const count = inputs.length / 2;
  const color = new Float32Array(count * 4);
  for (let i = 0; i < count; i++) {
    color[i * 4] = inputs[i * 2]!;
    color[i * 4 + 1] = inputs[i * 2 + 1]!;
    color[i * 4 + 3] = 1;
  }
  return color;
}
