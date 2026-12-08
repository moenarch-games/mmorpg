import * as THREE from "three";
import type { GLTF, GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

/**
 * Dressed figures at the body and garment levels of detail asset-tooling #995 publishes (#1735), the WebGL 2 side of
 * what both Rust clients draw (`skinned::Model::drawn_level`). A piece's levels sit in its `<variant>.lods` glTF: one
 * scene per level after lod0, finest first, whose meshes draw lod0's vertices with their own indices; a level's node
 * is `<lod0 node>.<level>` and its mesh's `extras.lod0Primitives` names the lod0 primitive each of its primitives
 * stands for. A figure switches as a whole: the body's chain picks one level from its bounding sphere's projected
 * size and the preset's bias, and every worn piece draws that level. A geometry carries its levels' indices in
 * `userData.lodLevels` (level 1 first; an empty index where the level leaves it out) and draws them through
 * {@link levelGeometry}, which shares its attributes. Presentation only: joints, sockets and grips are lod0's.
 */

/** A body's chain as the shared `lod::body_lods` reads it (`bodyLodChain`): per level its smallest projected size and largest bias. */
export type FigureChain = { radius: number; centre: readonly [number, number, number]; minScreenSize: readonly number[]; maxBias: readonly (number | null)[] };

/** Levels after lod0 by lod0 primitive (its node's name and its index in the node's mesh), as {@link levelIndices} reads them. */
export type LevelIndices = { levels: number; of(node: string, primitive: number): Uint32Array[] };

/**
 * The level a figure seen at projected size `size` (its sphere's radius over distance × tan(fovY / 2)) draws under the
 * preset's `bias`: the first, finest first, the bias may draw whose `minScreenSize` times the bias is at most `size`;
 * the coarsest otherwise (`lod::EntryLods::level`).
 */
export function figureLevel(chain: FigureChain, size: number, bias: number): number {
  const found = chain.minScreenSize.findIndex((min, i) => {
    const most = chain.maxBias[i];
    return (most === null || most === undefined || bias <= most) && min * bias <= size;
  });
  return found < 0 ? chain.minScreenSize.length - 1 : found;
}

/** The lod0 node and glTF primitive a loaded mesh draws, from the loader's associations; null for anything else. */
export function primitiveOf(gltf: GLTF, object: THREE.Object3D): { node: string; primitive: number } | null {
  const association = gltf.parser.associations.get(object) as { meshes?: number; primitives?: number } | undefined;
  if (association?.meshes === undefined || association.primitives === undefined) { return null; }
  const nodes = (gltf.parser.json as { nodes?: { name?: string; mesh?: number }[] }).nodes ?? [];
  const node = nodes.find((each) => each.mesh === association.meshes)?.name;
  return node === undefined ? null : { node, primitive: association.primitives };
}

/**
 * The levels in a piece's loaded `<variant>.lods` glTF (#1735), read from its JSON as the Rust clients read them
 * (`skinned::LevelIndices::parse`): each node named `<lod0 node>.<scene>` draws that scene's level, and its mesh's
 * primitives give their index accessors to the lod0 primitives `extras.lod0Primitives` names. Not through the
 * loader's `associations`: three's GLTFLoader keeps those only for the objects of the last scene it loaded, so in a
 * file of several scenes no level primitive was found and every figure drew nothing past lod0 (#1778).
 */
export async function levelIndices(lods: GLTF): Promise<LevelIndices> {
  type Json = {
    scenes?: { name?: string }[];
    nodes?: { name?: string; mesh?: number }[];
    meshes?: { extras?: { lod0Primitives?: number[] }; primitives?: { indices?: number }[] }[];
  };
  const json = lods.parser.json as Json;
  const names = (json.scenes ?? []).map((scene) => scene.name ?? "");
  const found = new Map<string, Uint32Array[]>();
  for (const { name, mesh } of json.nodes ?? []) {
    if (name === undefined || mesh === undefined) { continue; }
    const level = names.findIndex((scene) => scene !== "" && name.endsWith(`.${scene}`));
    const definition = json.meshes?.[mesh];
    if (level < 0 || !definition) { continue; }
    const node = name.slice(0, -names[level]!.length - 1);
    const sources = definition.extras?.lod0Primitives ?? [];
    for (const [primitive, { indices }] of (definition.primitives ?? []).entries()) {
      const source = sources[primitive];
      if (source === undefined || indices === undefined) { continue; }
      const accessor = await lods.parser.getDependency("accessor", indices) as THREE.BufferAttribute;
      const key = `${node}#${source}`;
      let levels = found.get(key);
      if (!levels) { found.set(key, levels = names.map(() => new Uint32Array(0))); }
      // Several primitives standing for one lod0 primitive draw together, as the Rust clients extend them.
      const own = Uint32Array.from(accessor.array as ArrayLike<number>);
      const before = levels[level]!;
      const joined = new Uint32Array(before.length + own.length);
      joined.set(before);
      joined.set(own, before.length);
      levels[level] = joined;
    }
  }
  return {
    levels: names.length,
    of: (node, primitive) => found.get(`${node}#${primitive}`) ?? names.map(() => new Uint32Array(0)),
  };
}

/** Gives every mesh of the loaded lod0 `base` its levels from `levels` (#1735), on its (shared) geometry. */
export function attachLevels(base: GLTF, levels: LevelIndices): void {
  base.scene.traverse((object) => {
    if (!(object instanceof THREE.Mesh)) { return; }
    const at = primitiveOf(base, object);
    if (at) { object.geometry.userData.lodLevels = levels.of(at.node, at.primitive); }
  });
}

/**
 * `geometry` drawing its level `level` (0: itself), made on first ask and sharing its attributes, so the GPU holds
 * its vertices once; one drawing nothing where the level leaves it out. Freed with it.
 */
export function levelGeometry(geometry: THREE.BufferGeometry, level: number): THREE.BufferGeometry {
  const levels = geometry.userData.lodLevels as Uint32Array[] | undefined;
  if (level === 0 || !levels || levels.length === 0) { return geometry; }
  const at = Math.min(level, levels.length);
  const indices = levels[at - 1]!;
  let made = geometry.userData.lodGeometries as (THREE.BufferGeometry | undefined)[] | undefined;
  if (!made) {
    made = geometry.userData.lodGeometries = [];
    geometry.addEventListener("dispose", () => {
      for (const each of made ?? []) { each?.dispose(); }
    });
  }
  let drawn = made[at - 1];
  if (!drawn) {
    drawn = new THREE.BufferGeometry();
    for (const [name, attribute] of Object.entries(geometry.attributes)) { drawn.setAttribute(name, attribute); }
    drawn.morphAttributes = geometry.morphAttributes;
    drawn.morphTargetsRelative = geometry.morphTargetsRelative;
    drawn.setIndex(new THREE.BufferAttribute(indices, 1));
    if (!geometry.boundingSphere) { geometry.computeBoundingSphere(); }
    drawn.boundingSphere = geometry.boundingSphere;
    drawn.boundingBox = geometry.boundingBox;
    drawn.name = `${geometry.name}:lod${at}`;
    made[at - 1] = drawn;
  }
  return drawn;
}

/** `levels` of a source drawn through a bind that keeps its vertex order (`bindGeometry`), its winding `flipped`. */
export function boundLevels(levels: readonly Uint32Array[], flipped: boolean): Uint32Array[] {
  return levels.map((indices) => {
    if (!flipped) { return indices; }
    const out = Uint32Array.from(indices);
    for (let i = 0; i + 2 < out.length; i += 3) { [out[i + 1], out[i + 2]] = [out[i + 2]!, out[i + 1]!]; }
    return out;
  });
}

/**
 * The levels of geometries merged in order (`mergeGeometries`): each part's level, its coarsest past the levels it
 * has, its full index where it has none, offset by the vertices before it. Empty when no part has levels.
 */
export function mergedLevels(parts: readonly THREE.BufferGeometry[]): Uint32Array[] {
  const count = Math.max(0, ...parts.map((part) => (part.userData.lodLevels as Uint32Array[] | undefined)?.length ?? 0));
  if (count === 0) { return []; }
  return Array.from({ length: count }, (_, level) => {
    const pieces: Uint32Array[] = [];
    let base = 0;
    for (const part of parts) {
      const own = part.userData.lodLevels as Uint32Array[] | undefined;
      const indices = own && own.length > 0 ? own[Math.min(level, own.length - 1)]!
        : Uint32Array.from((part.index?.array ?? []) as ArrayLike<number>);
      pieces.push(indices.map((index) => index + base));
      base += part.getAttribute("position").count;
    }
    const out = new Uint32Array(pieces.reduce((sum, piece) => sum + piece.length, 0));
    let at = 0;
    for (const piece of pieces) {
      out.set(piece, at);
      at += piece.length;
    }
    return out;
  });
}

/** Scratch: a figure's sphere centre in the world. */
const centre = new THREE.Vector3();

/**
 * One dressed figure's drawn level (#1735): its meshes with levels, each with its lod0 geometry, switched together
 * when the level its body's chain picks changes.
 */
export class FigureLevels {
  readonly #chain: FigureChain;
  readonly #meshes: { mesh: THREE.Mesh; base: THREE.BufferGeometry }[];
  #level = 0;

  constructor(chain: FigureChain, meshes: readonly THREE.Mesh[]) {
    this.#chain = chain;
    this.#meshes = meshes.map((mesh) => ({ mesh, base: mesh.geometry }));
  }

  /** The level drawn now. */
  get level(): number { return this.#level; }

  /** Whether `mesh` is drawn at the figure's level. */
  static carries(mesh: THREE.Mesh): boolean {
    return ((mesh.geometry.userData.lodLevels as Uint32Array[] | undefined)?.length ?? 0) > 0;
  }

  /**
   * Draws the level the figure standing at `root` (its feet, scaled as drawn) takes, seen by `camera` under the
   * preset's `bias`; a mesh the level leaves out draws nothing. Switching costs nothing while the level holds.
   */
  update(root: THREE.Object3D, camera: THREE.PerspectiveCamera, bias: number): void {
    const scale = root.scale.y;
    centre.set(root.position.x, root.position.y + this.#chain.centre[1] * scale, root.position.z);
    const distance = Math.max(1e-3, centre.distanceTo(camera.position));
    const tan = Math.max(1e-6, Math.tan(THREE.MathUtils.degToRad(camera.fov) / 2));
    const level = figureLevel(this.#chain, this.#chain.radius * scale / (distance * tan), bias);
    if (level === this.#level) { return; }
    this.#level = level;
    for (const { mesh, base } of this.#meshes) {
      mesh.geometry = levelGeometry(base, level);
    }
  }

  /** Puts every mesh back on its lod0 geometry, which its owner frees. */
  reset(): void {
    this.#level = 0;
    for (const { mesh, base } of this.#meshes) {
      mesh.geometry = base;
    }
  }
}

/**
 * Loads a piece's `<variant>.lods` glTF at `url` for its levels' indices alone (#1735): its images, textures and
 * materials are left out, since every level draws with lod0's.
 */
export async function loadLevels(loader: GLTFLoader, url: string): Promise<LevelIndices> {
  const response = await fetch(url);
  if (!response.ok) { throw new Error(`${url} ${response.status}`); }
  type Json = {
    images?: unknown; textures?: unknown; samplers?: unknown; materials?: unknown;
    meshes?: { primitives?: { material?: unknown }[] }[]; extensionsUsed?: string[]; extensionsRequired?: string[];
  };
  const json = await response.json() as Json;
  delete json.images;
  delete json.textures;
  delete json.samplers;
  delete json.materials;
  for (const mesh of json.meshes ?? []) {
    for (const primitive of mesh.primitives ?? []) { delete primitive.material; }
  }
  const geometric = (name: string) => !/^(KHR_texture_|EXT_texture_|KHR_materials_)/.test(name);
  if (json.extensionsUsed) { json.extensionsUsed = json.extensionsUsed.filter(geometric); }
  if (json.extensionsRequired) { json.extensionsRequired = json.extensionsRequired.filter(geometric); }
  const gltf = await loader.parseAsync(JSON.stringify(json), url.slice(0, url.lastIndexOf("/") + 1));
  return levelIndices(gltf);
}

/** `levels` as `addPrimitive` takes them: every level's indices concatenated, and each level's count. */
export function packedLevels(levels: readonly Uint32Array[]): { indices: Uint32Array; counts: Uint32Array } {
  const indices = new Uint32Array(levels.reduce((sum, level) => sum + level.length, 0));
  let at = 0;
  for (const level of levels) {
    indices.set(level, at);
    at += level.length;
  }
  return { indices, counts: Uint32Array.from(levels, (level) => level.length) };
}
