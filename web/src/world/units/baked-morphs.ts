import * as THREE from "three";

/**
 * Morphs baked into geometry at their weights (#1919). Faces, age and build are set once per look, while three packs
 * every morph target of a geometry into a texture at its first draw, for each level of detail anew: 200–300 ms in the
 * first world frames. A figure's merged meshes bake them as they merge (`mergeUnitMeshes`); the meshes that stay their
 * own draw (heads, brows, eyes) take a {@link bakeMorphs} geometry.
 */

/** `attribute`'s values, `size` a vertex one after another: its own array where that already holds them so, else a copy. */
export function components(attribute: THREE.BufferAttribute | THREE.InterleavedBufferAttribute, size: number): ArrayLike<number> {
  if (attribute instanceof THREE.BufferAttribute && attribute.itemSize === size && !attribute.normalized) { return attribute.array; }
  const out = new Float64Array(attribute.count * size);
  for (let i = 0; i < attribute.count; i++) {
    for (let c = 0; c < size; c++) { out[i * size + c] = attribute.getComponent(i, c); }
  }
  return out;
}

/** `mesh`'s positions or normals with its morph targets added at their weights, three floats a vertex; zeros without the attribute. */
export function morphed(mesh: THREE.Mesh, name: "position" | "normal"): Float32Array {
  const source = mesh.geometry;
  const base = source.getAttribute(name);
  const count = source.getAttribute("position").count;
  const out = new Float32Array(count * 3);
  const from = base ? components(base, 3) : null;
  if (from) {
    for (let at = 0; at < out.length; at++) { out[at] = from[at]!; }
  }
  const influences = mesh.morphTargetInfluences ?? [];
  const relative = source.morphTargetsRelative;
  (source.morphAttributes[name] ?? []).forEach((target, k) => {
    const weight = influences[k] ?? 0;
    if (weight === 0) { return; }
    const values = components(target, 3);
    for (let at = 0; at < out.length; at++) { out[at]! += weight * (relative || !from ? values[at]! : values[at]! - from[at]!); }
  });
  return out;
}

/** A source geometry at one set of weights, shared by every mesh that shows it. */
type Baked = { geometry: THREE.BufferGeometry; users: number; drop(): void };

const bakes = new WeakMap<THREE.BufferGeometry, Map<string, Baked>>();

/**
 * Draws `mesh` with its morphs baked at their weights, which then no longer change, and returns what gives the geometry
 * back: its last user frees it. Everything but positions and normals is the source's own, as are its bounds, which hold
 * every weight. Null, leaving `mesh` as it is, when its geometry has no morph targets.
 */
export function bakeMorphs(mesh: THREE.Mesh): (() => void) | null {
  const source = mesh.geometry;
  if (!source.morphAttributes.position && !source.morphAttributes.normal) { return null; }
  let looks = bakes.get(source);
  if (!looks) { bakes.set(source, looks = new Map()); }
  const key = (mesh.morphTargetInfluences ?? []).join();
  let baked = looks.get(key);
  if (!baked) {
    const geometry = bake(mesh);
    baked = { geometry, users: 0, drop: () => { looks.delete(key); } };
    looks.set(key, baked);
  }
  const taken = baked;
  taken.users += 1;
  mesh.geometry = taken.geometry;
  delete mesh.morphTargetInfluences;
  delete mesh.morphTargetDictionary;
  let held = true;
  return () => {
    if (!held) { return; }
    held = false;
    taken.users -= 1;
    if (taken.users > 0) { return; }
    taken.drop();
    free(taken.geometry, source);
  };
}

function bake(mesh: THREE.Mesh): THREE.BufferGeometry {
  const source = mesh.geometry;
  const geometry = new THREE.BufferGeometry();
  for (const [name, attribute] of Object.entries(source.attributes)) { geometry.setAttribute(name, attribute); }
  geometry.setAttribute("position", new THREE.BufferAttribute(morphed(mesh, "position"), 3));
  if (source.getAttribute("normal")) { geometry.setAttribute("normal", new THREE.BufferAttribute(morphed(mesh, "normal"), 3)); }
  geometry.setIndex(source.index);
  for (const { start, count, materialIndex } of source.groups) { geometry.addGroup(start, count, materialIndex); }
  geometry.setDrawRange(source.drawRange.start, source.drawRange.count);
  if (!source.boundingSphere) { source.computeBoundingSphere(); }
  geometry.boundingSphere = source.boundingSphere;
  geometry.boundingBox = source.boundingBox;
  geometry.name = `${source.name}:baked`;
  if (source.userData.lodLevels) { geometry.userData.lodLevels = source.userData.lodLevels; }
  return geometry;
}

/** Disposes `geometry` and its levels (`levelGeometry`), leaving the GPU buffers they share with `source` to it. */
function free(geometry: THREE.BufferGeometry, source: THREE.BufferGeometry): void {
  const levels = (geometry.userData.lodGeometries as (THREE.BufferGeometry | undefined)[] | undefined) ?? [];
  for (const each of [geometry, ...levels]) {
    if (!each) { continue; }
    for (const [name, attribute] of Object.entries(source.attributes)) {
      if (each.getAttribute(name) === attribute) { each.deleteAttribute(name); }
    }
    if (each.index === source.index) { each.setIndex(null); }
  }
  geometry.dispose();
}
