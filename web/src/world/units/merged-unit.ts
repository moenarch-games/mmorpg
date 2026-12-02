import * as THREE from "three";
import { mergeGeometries } from "three/examples/jsm/utils/BufferGeometryUtils.js";
import { SHADOW_ONLY } from "../static-batches";
import { bakeShadowLevels } from "../shadow-bake";
import { closedSurface, UNIT_SHADOW_LEVELS } from "../shadow-lod";

/**
 * Merges a unit model's meshes into one `SkinnedMesh` per material class (#615): a Quaternius or Ranger unit is 10–23
 * meshes with one material each, and every mesh is one draw in the main pass and again in every sun cascade.
 *
 * Meshes merge when their materials differ only in base colour (and alpha), which moves into the vertex `color`
 * attribute the lit material multiplies by (glTF `COLOR_0`): same textures, metallic, roughness, emissive, alpha
 * test and sides. Two kinds merge further: plain materials (no map) across metallic and roughness, which move into a
 * small palette texture (glTF's metallic-roughness texture, one texel per pair), and armour plates whose only map is
 * their own baked occlusion, which share one atlas of those maps (compressed blocks copied tile by tile, UVs moved
 * into each tile). Each merged vertex keeps its own joints and weights; a rigid mesh (a plate, a held item, a hair
 * cut on its socket) becomes a joint itself, so it still follows its holder when a bow, dagger or crossbow moves
 * between sockets or a hanging item swings. The merged meshes' skeleton names every source's joints with that
 * source's inverse bind matrices, and their geometry sits in each source's bind space (`bindMatrix` and morph targets
 * baked: faces, age and build are set once per look), so the bind matrix is the identity.
 *
 * Every skin of the unit draws from that one skeleton where it can (its joints lead it in order), so the unit's
 * joint palette is computed and uploaded once a frame rather than once per skinned mesh (`SkeletonUtils.clone` gives
 * each mesh its own).
 *
 * Left as they are: hidden meshes, meshes under `keep` (holders whose visibility toggles, e.g. a throwable), blended
 * materials (they sort per object, back to front) and multi-material meshes. Each merged source is replaced by an
 * empty node with its name and transform, so joints, sockets and holders under it and name lookups stay put.
 * Presentation only.
 */
export function mergeUnitMeshes(model: THREE.Object3D, keep: ReadonlySet<THREE.Object3D>, casts: (mesh: THREE.Mesh) => boolean = () => true): MergedUnit {
  model.updateMatrixWorld(true);
  const groups = new Map<string, { material: THREE.Material; sources: THREE.Mesh[] }>();
  const skinned: THREE.SkinnedMesh[] = [];
  const visit = (object: THREE.Object3D) => {
    if (!object.visible || keep.has(object)) { return; }
    if (object instanceof THREE.SkinnedMesh) { skinned.push(object); }
    if (object instanceof THREE.Mesh && !(object instanceof THREE.InstancedMesh)) {
      const key = mergeKey(object);
      if (key !== null) {
        let group = groups.get(key);
        if (!group) { groups.set(key, group = { material: object.material as THREE.Material, sources: [] }); }
        group.sources.push(object);
      }
    }
    for (const child of object.children) { visit(child); }
  };
  visit(model);
  // One joint palette for the whole unit, led by its largest skin, so it is computed and uploaded once a frame.
  const bones: THREE.Object3D[] = [];
  const inverses: THREE.Matrix4[] = [];
  const slots = new Map<THREE.Object3D, { inverse: THREE.Matrix4; slot: number }[]>();
  const slot = (bone: THREE.Object3D, inverse: THREE.Matrix4): number => {
    const known = slots.get(bone) ?? [];
    const found = known.find((entry) => entry.inverse.equals(inverse));
    if (found) { return found.slot; }
    bones.push(bone);
    inverses.push(inverse.clone());
    known.push({ inverse, slot: bones.length - 1 });
    slots.set(bone, known);
    return bones.length - 1;
  };
  const lead = skinned.reduce<THREE.SkinnedMesh | null>((best, mesh) => (best && best.skeleton.bones.length >= mesh.skeleton.bones.length ? best : mesh), null);
  lead?.skeleton.bones.forEach((bone, i) => slot(bone, lead.skeleton.boneInverses[i]!));
  const merged: { mesh: THREE.SkinnedMesh; sources: THREE.Mesh[] }[] = [];
  // Every opaque mesh also casts through the unit's shadow proxy, in one draw per sidedness and shadow view.
  const shadows = { single: [] as THREE.BufferGeometry[], double: [] as THREE.BufferGeometry[] };
  for (const { material, sources } of groups.values()) {
    const shadow = sharedShadow(material);
    if (sources.length < 2) {
      const [source] = sources;
      if (!shadow || !source || !casts(source)) { continue; }
      // A mesh left as it is casts through the proxy too: a skin by its own joints, a rigid mesh as a joint itself.
      const geometry = source instanceof THREE.SkinnedMesh
        ? bindGeometry(source, source.bindMatrix, source.skeleton.bones.map((bone, i) => slot(bone, source.skeleton.boneInverses[i]!)), null, false, false, null)
        : bindGeometry(source, source.matrixWorld, null, slot(source, source.matrixWorld.clone().invert()), false, false, null);
      shadows[shadow].push(shadowShape(geometry));
      geometry.dispose();
      source.userData.notShadowCaster = true;
      continue;
    }
    const standard = material instanceof THREE.MeshStandardMaterial ? material : null;
    // Plates each with their own baked occlusion (and no other map) share one tiled occlusion texture.
    const occlusion = standard?.aoMap && tileable(standard)
      ? occlusionAtlas(sources.map((source) => (source.material as THREE.MeshStandardMaterial).aoMap!)) : null;
    // Plain materials (no map) of several metallic and roughness factors read them from a texel each.
    const surfaces = standard && plain(standard) ? surfacePalette(sources.map((source) => source.material as THREE.MeshStandardMaterial)) : null;
    const textured = surfaces !== null || sources.some((source) => source.geometry.getAttribute("uv") !== undefined);
    const tangents = sources.every((source) => source.geometry.getAttribute("tangent") !== undefined);
    const geometries = sources.map((source, i) => {
      const stand = standIn(source);
      const tile = occlusion?.tiles[i];
      const texel = surfaces?.texels[i];
      const uvOf: UvOf | null = tile ? (u, v) => [(tile.column + u) / tile.columns, (tile.row + v) / tile.rows]
        : texel ? () => texel : null;
      if (source instanceof THREE.SkinnedMesh) {
        const map = source.skeleton.bones.map((bone, i) => slot(bone, source.skeleton.boneInverses[i]!));
        return bindGeometry(source, source.bindMatrix, map, null, textured, tangents, uvOf);
      }
      // A rigid mesh rides its stand-in as a joint: bound where it is now, it moves as the stand-in moves.
      const at = slot(stand, source.matrixWorld.clone().invert());
      return bindGeometry(source, source.matrixWorld, null, at, textured, tangents, uvOf);
    });
    const geometry = mergeGeometries(geometries);
    // The approved figure's body parts (#1436) carry index-only levels over their own vertices: the merged mesh keeps
    // each level over the merged vertices; a source without levels draws its full detail at every level.
    const lower = levelIndices(sources, geometries);
    if (shadow) { shadows[shadow].push(...geometries.map(shadowShape)); }
    for (const part of geometries) { part.dispose(); }
    if (!geometry) { throw new Error("A unit's meshes failed to merge."); }
    const own = material.clone();
    if ("color" in own && own.color instanceof THREE.Color) { own.color.setRGB(1, 1, 1); }
    if (own instanceof THREE.MeshStandardMaterial) {
      if (occlusion) { own.aoMap = occlusion.texture; }
      if (surfaces) {
        own.metalness = 1;
        own.roughness = 1;
        own.roughnessMap = own.metalnessMap = surfaces.texture;
      }
    }
    own.opacity = 1;
    const mesh = new THREE.SkinnedMesh(geometry, own);
    if (lower.length > 0) {
      geometry.computeBoundingSphere();
      mesh.userData.levels = levelGeometries(geometry, lower);
    }
    mesh.name = `merged:${sources.map((source) => source.name).join("+")}`.slice(0, 120);
    if (shadow) { mesh.userData.notShadowCaster = true; }
    merged.push({ mesh, sources });
  }
  const skeleton = new THREE.Skeleton(bones as THREE.Bone[], inverses);
  for (const { mesh } of merged) {
    mesh.bind(skeleton, new THREE.Matrix4());
    model.add(mesh);
  }
  // Closed double-sided shapes cast the same shadow from their front faces alone: when all of them are, the unit casts
  // through one single-sided proxy (#1083), no extra draw.
  if (shadows.double.length > 0 && shadows.double.every(closedSurface)) {
    shadows.single.push(...shadows.double);
    shadows.double = [];
  }
  const proxies: THREE.SkinnedMesh[] = [];
  const levels: Promise<void>[] = [];
  const unit: MergedUnit = { meshes: merged.map(({ mesh }) => mesh), shadows: proxies, skeleton, shadowLevels: Promise.resolve(), released: false };
  // A mesh left as it is with levels (the approved figure's eyes and brows, #1436) draws them from geometries shared by
  // every clone of its source, built once.
  model.traverse((object) => {
    if (!(object instanceof THREE.Mesh) || object.userData.levels) { return; }
    const lod = object.geometry.userData.lodIndices as Uint32Array[] | undefined;
    if (!lod) { return; }
    object.geometry.userData.levelGeometries ??= levelGeometries(object.geometry, lod);
    object.userData.levels = object.geometry.userData.levelGeometries;
    object.userData.sharedGeometry = true;
  });
  for (const side of ["single", "double"] as const) {
    const shapes = shadows[side];
    if (shapes.length === 0) { continue; }
    const full = mergeGeometries(shapes);
    for (const shape of shapes) { shape.dispose(); }
    if (!full) { throw new Error("A unit's shadow casters failed to merge."); }
    // Drawn only by the shadow views: the main pass skips its invisible material (see `SHADOW_ONLY`).
    const proxy = new THREE.SkinnedMesh(full, SHADOW_ONLY[side]);
    proxy.name = `shadow:${side}`;
    proxy.userData.shadowOnly = true;
    // Per sun cascade a simplified proxy (#1083): the near one about a third of the triangles, the far ones a tenth.
    // Simplified in a worker (#1122): until its levels arrive, the proxy casts its full shape.
    levels.push(bakeShadowLevels(full, UNIT_SHADOW_LEVELS).then((shadow) => {
      if (shadow && !unit.released) { proxy.userData.shadowGeometry = shadow; }
    }));
    proxy.bind(skeleton, new THREE.Matrix4());
    model.add(proxy);
    proxies.push(proxy);
  }
  const gone = new Set(merged.flatMap(({ sources }) => sources));
  for (const mesh of skinned) {
    // A skin whose joints lead the palette in order (the body's, an outfit's) draws from it as it is.
    const own = mesh.skeleton;
    if (!gone.has(mesh) && own.bones.every((bone, i) => bones[i] === bone && inverses[i]!.equals(own.boneInverses[i]!))) {
      mesh.skeleton = skeleton;
    }
  }
  unit.shadowLevels = Promise.all(levels).then(() => {});
  return unit;
}

/**
 * Whether the shadow views draw `material` (a glTF material, before it becomes a `LitMaterial`) with their shared
 * shadow material, single- or double-sided, as `castsWithSharedShadow` decides for its `LitMaterial`: opaque, not
 * cut out by alpha.
 */
function sharedShadow(material: THREE.Material): "single" | "double" | null {
  if (material.transparent || material.alphaTest > 0) { return null; }
  return material.side === THREE.DoubleSide ? "double" : "single";
}

/** A merge-layout geometry's positions, joints, weights and indices alone: all a shadow proxy needs. */
function shadowShape(geometry: THREE.BufferGeometry): THREE.BufferGeometry {
  const shape = new THREE.BufferGeometry();
  for (const name of ["position", "skinIndex", "skinWeight"]) { shape.setAttribute(name, geometry.getAttribute(name)); }
  shape.setIndex(geometry.index);
  return shape;
}

/**
 * A unit's merged meshes, its shadow proxies (one per sidedness) and its shared joint palette, which it frees when
 * dropped (`released`). `shadowLevels` settles once the proxies' simplified levels arrived (#1122).
 */
export type MergedUnit = {
  meshes: THREE.SkinnedMesh[]; shadows: THREE.SkinnedMesh[]; skeleton: THREE.Skeleton; shadowLevels: Promise<void>; released: boolean;
};

/** The material class a mesh merges in, or null when it stays its own draw. */
function mergeKey(mesh: THREE.Mesh): string | null {
  const material = mesh.material;
  if (Array.isArray(material) || material.transparent || mesh.geometry.getAttribute("position") === undefined) { return null; }
  const id = (texture: THREE.Texture | null | undefined) => texture?.uuid ?? "-";
  const common = [material.alphaTest, material.side];
  if (material instanceof THREE.MeshBasicMaterial) { return ["basic", id(material.map), ...common].join("|"); }
  if (!(material instanceof THREE.MeshStandardMaterial)) { return null; }
  const { emissive, emissiveIntensity: strength } = material;
  const glow = [emissive.r * strength, emissive.g * strength, emissive.b * strength];
  // Plain materials merge across metallic and roughness, which move into a palette texture.
  if (plain(material)) { return ["plain", ...common, ...glow].join("|"); }
  const occlusion = tileable(material) ? `tile:${tileLayout(material.aoMap!)}` : id(material.aoMap);
  return [
    "standard", id(material.map), ...common, material.metalness, material.roughness,
    id(material.roughnessMap ?? material.metalnessMap), id(material.normalMap), occlusion, ...glow, id(material.emissiveMap),
  ].join("|");
}

/** Whether `material` has no map at all: its surface is its factors. */
function plain(material: THREE.MeshStandardMaterial): boolean {
  return !material.map && !material.normalMap && !material.roughnessMap && !material.metalnessMap && !material.aoMap
    && !material.emissiveMap;
}

/** Maps a source vertex's UV (0, 0 without one) to its merged UV. */
type UvOf = (u: number, v: number) => [number, number];

/** Surface palettes per set of metallic and roughness pairs, shared by every unit with that set (#615). */
const palettes = new Map<string, THREE.DataTexture>();

/**
 * A row of texels holding `materials`' roughness (green) and metallic (blue) factors as glTF's metallic-roughness
 * texture does, exact (32-bit float, nearest), and the texel centre each material's vertices take; null when they
 * all share one pair, which the factors carry as they are.
 */
function surfacePalette(materials: readonly THREE.MeshStandardMaterial[]): { texture: THREE.DataTexture; texels: [number, number][] } | null {
  const pairs = [...new Set(materials.map((material) => `${material.roughness}:${material.metalness}`))];
  if (pairs.length < 2) { return null; }
  const key = pairs.join("+");
  let texture = palettes.get(key);
  if (!texture) {
    const data = new Float32Array(pairs.length * 4);
    pairs.forEach((pair, i) => {
      const [roughness, metalness] = pair.split(":").map(Number);
      data.set([0, roughness!, metalness!, 1], i * 4);
    });
    texture = new THREE.DataTexture(data, pairs.length, 1, THREE.RGBAFormat, THREE.FloatType);
    texture.name = "surface-palette";
    texture.magFilter = texture.minFilter = THREE.NearestFilter;
    texture.colorSpace = THREE.NoColorSpace;
    texture.needsUpdate = true;
    palettes.set(key, texture);
  }
  const texels = materials.map((material): [number, number] => [
    (pairs.indexOf(`${material.roughness}:${material.metalness}`) + 0.5) / pairs.length, 0.5,
  ]);
  return { texture, texels };
}

/** Whether `material`'s occlusion map can share a tiled atlas: its only map, and one whose blocks can be copied. */
function tileable(material: THREE.MeshStandardMaterial): boolean {
  return material.aoMap !== null && tileLayout(material.aoMap) !== null && !material.map && !material.normalMap
    && !material.roughnessMap && !material.metalnessMap && !material.emissiveMap;
}

/**
 * The layout an occlusion atlas tile must share, or null when `texture` cannot tile: a compressed texture still on the
 * CPU, square, with a full mip chain of 4×4 blocks (8 or 16 bytes each, BC/ETC2/ASTC 4×4).
 */
function tileLayout(texture: THREE.Texture): string | null {
  if (!(texture instanceof THREE.CompressedTexture)) { return null; }
  const levels = texture.mipmaps as { data: ArrayBufferView; width: number; height: number }[];
  const top = levels[0];
  if (!top || top.width !== top.height || top.width < 16 || !Number.isInteger(Math.log2(top.width))) { return null; }
  const blocks = (top.width / 4) * (top.height / 4);
  const bytes = top.data.byteLength / blocks;
  if (bytes !== 8 && bytes !== 16) { return null; }
  return [texture.format, texture.type, top.width, levels.length, bytes, texture.colorSpace, texture.channel,
    texture.magFilter, texture.minFilter].join(":");
}

/** One mesh's place in an occlusion atlas: its column and row of `columns` × `rows` equal tiles. */
type Tile = { column: number; row: number; columns: number; rows: number };

/** Atlases built per set of occlusion maps, shared by every unit wearing that set (#615). */
const atlases = new Map<string, THREE.CompressedTexture>();

/**
 * One texture holding `textures` (equal layouts, see {@link tileLayout}) as a grid of tiles, built by copying their
 * compressed blocks row by row, and each texture's tile. Levels stop where a tile is one block wide; the tiles are
 * clamped to their edge only by the UVs inside them (baked occlusion islands keep off the border).
 */
function occlusionAtlas(textures: readonly THREE.Texture[]): { texture: THREE.CompressedTexture; tiles: Tile[] } {
  const distinct = [...new Set(textures)];
  const columns = Math.ceil(Math.sqrt(distinct.length));
  const rows = Math.ceil(distinct.length / columns);
  const tiles = textures.map((texture) => {
    const index = distinct.indexOf(texture);
    return { column: index % columns, row: Math.floor(index / columns), columns, rows };
  });
  if (distinct.length === 1) { return { texture: distinct[0] as THREE.CompressedTexture, tiles }; }
  const key = distinct.map((texture) => texture.uuid).join("+");
  let atlas = atlases.get(key);
  if (!atlas) {
    const sources = distinct as THREE.CompressedTexture[];
    const first = sources[0]!;
    const top = (first.mipmaps as { data: ArrayBufferView; width: number }[])[0]!;
    const bytes = top.data.byteLength / (top.width / 4) ** 2;
    const mipmaps: { data: Uint8Array; width: number; height: number }[] = [];
    for (let level = 0; top.width >> level >= 4; level++) {
      const across = (top.width >> level) / 4;
      const row = across * bytes;
      const data = new Uint8Array(columns * rows * across * across * bytes);
      sources.forEach((source, index) => {
        const mip = (source.mipmaps as { data: ArrayBufferView }[])[level]!.data;
        const from = new Uint8Array(mip.buffer, mip.byteOffset, mip.byteLength);
        const column = index % columns;
        const tileRow = Math.floor(index / columns);
        for (let y = 0; y < across; y++) {
          data.set(from.subarray(y * row, (y + 1) * row), ((tileRow * across + y) * columns * across + column * across) * bytes);
        }
      });
      mipmaps.push({ data, width: columns * across * 4, height: rows * across * 4 });
    }
    atlas = new THREE.CompressedTexture(mipmaps, mipmaps[0]!.width, mipmaps[0]!.height, first.format, first.type);
    atlas.name = "occlusion-atlas";
    atlas.colorSpace = first.colorSpace;
    atlas.channel = first.channel;
    atlas.magFilter = first.magFilter;
    atlas.minFilter = first.minFilter;
    atlas.wrapS = atlas.wrapT = THREE.ClampToEdgeWrapping;
    atlas.generateMipmaps = false;
    atlas.needsUpdate = true;
    atlases.set(key, atlas);
  }
  return { texture: atlas, tiles };
}

/**
 * The levels of detail of `geometry` for the approved figure (#1436): the geometry itself, then one geometry per coarser
 * level sharing all its vertex attributes and morph targets, only its index differing, so a level uploads one index
 * buffer and no vertices.
 */
export function levelGeometries(geometry: THREE.BufferGeometry, lower: readonly Uint32Array[]): THREE.BufferGeometry[] {
  return [geometry, ...lower.map((indices) => {
    const level = new THREE.BufferGeometry();
    for (const [name, attribute] of Object.entries(geometry.attributes)) { level.setAttribute(name, attribute); }
    level.morphAttributes = geometry.morphAttributes;
    level.morphTargetsRelative = geometry.morphTargetsRelative;
    level.setIndex(new THREE.BufferAttribute(indices, 1));
    level.boundingSphere = geometry.boundingSphere?.clone() ?? null;
    level.boundingBox = geometry.boundingBox?.clone() ?? null;
    return level;
  })];
}

/**
 * Draws level `level` (0 finest) of every mesh of `meshes` that has levels (`userData.levels`, #1436), its coarsest
 * past its last. Returns the triangles those meshes draw and how many changed geometry, for the work evidence.
 */
export function showLevel(meshes: readonly THREE.Mesh[], level: number): { triangles: number; swaps: number } {
  let triangles = 0;
  let swaps = 0;
  for (const mesh of meshes) {
    const levels = mesh.userData.levels as THREE.BufferGeometry[] | undefined;
    if (!levels) { continue; }
    const geometry = levels[Math.min(level, levels.length - 1)]!;
    if (mesh.geometry !== geometry) {
      mesh.geometry = geometry;
      swaps += 1;
    }
    triangles += (geometry.index?.count ?? 0) / 3;
  }
  return { triangles, swaps };
}

/** A figure with levels of detail (#1436): its root (at its feet), its levelled meshes and last frame's level (255: none). */
export type LevelledFigure = { root: THREE.Object3D; lods: readonly THREE.Mesh[]; level: number };

/** One frame's level selection (`figure-levels` in `.performance/contract.json`). */
export type LevelWork = {
  figures: number;
  /** Figures per level, finest first. */
  byLevel: number[];
  /** Triangles their levelled meshes draw. */
  triangles: number;
  /** Calls to `choose`: one a frame, whatever the crowd. */
  calls: number;
  /** Meshes whose geometry changed: only at a switch, none in a still frame. */
  swaps: number;
};

/** Half the man's stature: where a figure's camera distance is measured to (#1436). */
export const FIGURE_MIDDLE_METRES = 0.9;

/**
 * Picks every figure's level for a frame seen from `eye` (#1436): their distances (to their middle) and last levels go
 * to `choose` (the shared rule, `Record::level`, through the wasm wardrobe) in one call, and each figure draws the
 * level it answers.
 */
export function selectFigureLevels(figures: readonly LevelledFigure[], eye: THREE.Vector3, fovY: number, bias: number,
  choose: (distances: Float64Array, previous: Uint8Array, fovY: number, bias: number) => Uint8Array): LevelWork {
  const work: LevelWork = { figures: 0, byLevel: [0, 0, 0], triangles: 0, calls: 0, swaps: 0 };
  if (figures.length === 0) { return work; }
  const distances = new Float64Array(figures.length);
  const previous = new Uint8Array(figures.length);
  figures.forEach((figure, i) => {
    const { x, y, z } = figure.root.position;
    distances[i] = Math.hypot(eye.x - x, eye.y - (y + FIGURE_MIDDLE_METRES), eye.z - z);
    previous[i] = figure.level;
  });
  const levels = choose(distances, previous, fovY, bias);
  work.calls = 1;
  figures.forEach((figure, i) => {
    const level = levels[i] ?? 0;
    figure.level = level;
    work.figures += 1;
    work.byLevel[Math.min(level, 2)]! += 1;
    const shown = showLevel(figure.lods, level);
    work.triangles += shown.triangles;
    work.swaps += shown.swaps;
  });
  return work;
}

/**
 * The lower levels of a merge of `sources` (their merge-layout `geometries`, in order), over the merged vertices: per
 * level, each source's own indices at that level (its coarsest past its last, its full detail without any) moved by
 * the vertices before it. Empty when no source has levels (`geometry.userData.lodIndices`, #1436).
 */
function levelIndices(sources: readonly THREE.Mesh[], geometries: readonly THREE.BufferGeometry[]): Uint32Array[] {
  const own = sources.map((source) => (source.geometry.userData.lodIndices as Uint32Array[] | undefined) ?? []);
  const count = Math.max(0, ...own.map((levels) => levels.length));
  return Array.from({ length: count }, (_, level) => {
    const parts = geometries.map((geometry, i) => own[i]![Math.min(level, own[i]!.length - 1)] ?? geometry.index!.array);
    const out = new Uint32Array(parts.reduce((sum, part) => sum + part.length, 0));
    let at = 0;
    let base = 0;
    parts.forEach((part, i) => {
      for (let k = 0; k < part.length; k++) { out[at + k] = part[k]! + base; }
      at += part.length;
      base += geometries[i]!.getAttribute("position").count;
    });
    return out;
  });
}

/** Replaces `mesh` in its parent by an empty node with its name, transform and children; returns that node. */
function standIn(mesh: THREE.Mesh): THREE.Object3D {
  const stand = new THREE.Object3D();
  stand.name = mesh.name;
  stand.position.copy(mesh.position);
  stand.quaternion.copy(mesh.quaternion);
  stand.scale.copy(mesh.scale);
  stand.matrix.copy(mesh.matrix);
  stand.matrixWorld.copy(mesh.matrixWorld);
  stand.matrixAutoUpdate = mesh.matrixAutoUpdate;
  for (const child of [...mesh.children]) { stand.add(child); }
  const parent = mesh.parent!;
  parent.children[parent.children.indexOf(mesh)] = stand;
  stand.parent = parent;
  mesh.parent = null;
  return stand;
}

const v = new THREE.Vector3();
const n = new THREE.Vector3();
const t = new THREE.Vector4();

/**
 * `mesh`'s geometry in one merge layout: morphs baked at their influences, then positions, normals and tangents
 * through `bind`; the material's base colour and alpha in `color`; UVs (when `textured`) through `uvOf`; joints
 * remapped through `joints` (skinned) or all on the joint `rigid`.
 */
function bindGeometry(mesh: THREE.Mesh, bind: THREE.Matrix4, joints: number[] | null, rigid: number | null,
  textured: boolean, tangents: boolean, uvOf: UvOf | null): THREE.BufferGeometry {
  const source = mesh.geometry;
  const position = source.getAttribute("position");
  const normal = source.getAttribute("normal");
  const uv = source.getAttribute("uv");
  const tangent = source.getAttribute("tangent");
  const color = source.getAttribute("color");
  const skinIndex = source.getAttribute("skinIndex");
  const skinWeight = source.getAttribute("skinWeight");
  const count = position.count;
  const positions = new Float32Array(count * 3);
  const normals = new Float32Array(count * 3);
  for (let i = 0; i < count; i++) {
    positions.set([position.getX(i), position.getY(i), position.getZ(i)], i * 3);
    if (normal) { normals.set([normal.getX(i), normal.getY(i), normal.getZ(i)], i * 3); }
  }
  // Faces, age and build (#411, #380) are set once per look: bake them at their weights.
  const influences = mesh.morphTargetInfluences ?? [];
  const relative = source.morphTargetsRelative;
  for (const [name, into] of [["position", positions], ["normal", normals]] as const) {
    const targets = source.morphAttributes[name] ?? [];
    targets.forEach((target, k) => {
      const weight = influences[k] ?? 0;
      if (weight === 0) { return; }
      const base = name === "position" ? position : normal;
      for (let i = 0; i < count; i++) {
        for (let c = 0; c < 3; c++) {
          const value = target.getComponent(i, c);
          into[i * 3 + c]! += weight * (relative ? value : value - (base?.getComponent(i, c) ?? 0));
        }
      }
    });
  }
  const normalMatrix = new THREE.Matrix3().getNormalMatrix(bind);
  for (let i = 0; i < count; i++) {
    v.fromArray(positions, i * 3).applyMatrix4(bind).toArray(positions, i * 3);
    n.fromArray(normals, i * 3).applyMatrix3(normalMatrix).normalize().toArray(normals, i * 3);
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  geometry.setAttribute("normal", new THREE.BufferAttribute(normals, 3));
  if (textured) {
    const uvs = new Float32Array(count * 2);
    for (let i = 0; i < count; i++) {
      const [u, v] = uv ? [uv.getX(i), uv.getY(i)] : [0, 0];
      uvs.set(uvOf ? uvOf(u, v) : [u, v], i * 2);
    }
    geometry.setAttribute("uv", new THREE.BufferAttribute(uvs, 2));
  }
  if (tangents && tangent) {
    const out = new Float32Array(count * 4);
    for (let i = 0; i < count; i++) {
      t.fromBufferAttribute(tangent as THREE.BufferAttribute, i);
      v.set(t.x, t.y, t.z).transformDirection(bind);
      out.set([v.x, v.y, v.z, t.w], i * 4);
    }
    geometry.setAttribute("tangent", new THREE.BufferAttribute(out, 4));
  }
  const material = mesh.material as THREE.MeshStandardMaterial;
  const base = material.color ?? new THREE.Color(1, 1, 1);
  const alpha = material.opacity ?? 1;
  const colors = new Float32Array(count * 4);
  for (let i = 0; i < count; i++) {
    const [r, g, b, a] = color
      ? [color.getX(i), color.getY(i), color.getZ(i), color.itemSize === 4 ? color.getW(i) : 1] : [1, 1, 1, 1];
    colors.set([r * base.r, g * base.g, b * base.b, a * alpha], i * 4);
  }
  geometry.setAttribute("color", new THREE.BufferAttribute(colors, 4));
  const indices = new Uint16Array(count * 4);
  const weights = new Float32Array(count * 4);
  for (let i = 0; i < count; i++) {
    if (joints && skinIndex && skinWeight) {
      for (let c = 0; c < 4; c++) {
        weights[i * 4 + c] = skinWeight.getComponent(i, c);
        indices[i * 4 + c] = joints[skinIndex.getComponent(i, c)] ?? 0;
      }
    } else {
      indices[i * 4] = rigid ?? 0;
      weights[i * 4] = 1;
    }
  }
  geometry.setAttribute("skinIndex", new THREE.BufferAttribute(indices, 4));
  geometry.setAttribute("skinWeight", new THREE.BufferAttribute(weights, 4));
  const index = source.index;
  const order = index ? Array.from({ length: index.count }, (_, i) => index.getX(i)) : Array.from({ length: count }, (_, i) => i);
  // A mirrored bind (negative determinant) flips the winding; keep the faces facing out.
  if (bind.determinant() < 0) {
    for (let i = 0; i + 2 < order.length; i += 3) { [order[i + 1], order[i + 2]] = [order[i + 2]!, order[i + 1]!]; }
  }
  geometry.setIndex(order);
  return geometry;
}

/**
 * Frees what a dropped unit's skins own (#1005): the merged meshes' and shadow proxies' geometry, and once each the
 * joint palette (bone texture) of every skeleton the unit cloned for itself: the merged one, and those of skins left
 * unmerged (eyes, toggled holders), which `SkeletonUtils.clone` gave their own. A skin cloned plainly
 * (`Object3D.clone`) shares its bundle's skeleton, whose joints lie outside `model`; that skeleton is not the unit's
 * and stays.
 */
export function releaseUnit(model: THREE.Object3D, merged: MergedUnit): void {
  // Levels arriving later are not attached (and so never uploaded).
  merged.released = true;
  // With the shadow proxies' simplified levels (#1083), each once.
  const geometries = new Set([...merged.meshes, ...merged.shadows].map((mesh) => mesh.geometry));
  // A merged mesh's levels of detail (#1436), whichever it draws now.
  for (const mesh of merged.meshes) {
    for (const level of (mesh.userData.levels as THREE.BufferGeometry[] | undefined) ?? []) { geometries.add(level); }
  }
  for (const proxy of merged.shadows) {
    for (const level of (proxy.userData.shadowGeometry as THREE.BufferGeometry[] | undefined) ?? []) { geometries.add(level); }
  }
  for (const geometry of geometries) { geometry.dispose(); }
  const inside = new Set<THREE.Object3D>();
  const skeletons = new Set<THREE.Skeleton>([merged.skeleton]);
  model.traverse((object) => {
    inside.add(object);
    if (object instanceof THREE.SkinnedMesh) { skeletons.add(object.skeleton); }
  });
  for (const skeleton of skeletons) {
    if (skeleton.bones.every((bone) => inside.has(bone))) { skeleton.dispose(); }
  }
}
