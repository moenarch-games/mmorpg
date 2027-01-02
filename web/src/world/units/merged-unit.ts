import * as THREE from "three";
import { mergeGeometries } from "three/examples/jsm/utils/BufferGeometryUtils.js";
import { SHADOW_ONLY } from "../static-batches";
import { bakeShadowLevels } from "../shadow-bake";
import { closedSurface, UNIT_SHADOW_LEVELS } from "../shadow-lod";
import { bakeMorphs, components, morphed } from "./baked-morphs";
import { boundLevels, mergedLevels } from "./figure-lods";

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
    // The merged levels of detail (#1735): each source's, offset by the vertices before it.
    const lodLevels = geometry ? mergedLevels(geometries) : [];
    if (geometry && lodLevels.length > 0) { geometry.userData.lodLevels = lodLevels; }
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
  const unit: MergedUnit = { meshes: merged.map(({ mesh }) => mesh), shadows: proxies, skeleton, shadowLevels: Promise.resolve(), released: false, baked: [] };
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
  // What stays its own draw bakes its morphs too, sharing the rest of its geometry (#1919).
  const left: THREE.Mesh[] = [];
  model.traverse((object) => { if (object instanceof THREE.Mesh && !(object instanceof THREE.InstancedMesh)) { left.push(object); } });
  for (const mesh of left) {
    const release = bakeMorphs(mesh);
    if (release) { unit.baked.push(release); }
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
 * dropped (`released`). `shadowLevels` settles once the proxies' simplified levels arrived (#1122). `baked` gives back the
 * geometries of the meshes left unmerged whose morphs were baked (#1919).
 */
export type MergedUnit = {
  meshes: THREE.SkinnedMesh[]; shadows: THREE.SkinnedMesh[]; skeleton: THREE.Skeleton; shadowLevels: Promise<void>; released: boolean;
  baked: (() => void)[];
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

/** Writes to `out` from `at` the unit vector of (`x`, `y`, `z`) through the 3×3 matrix given row by row; zero stays zero. */
function unit(out: Float32Array, at: number, x: number, y: number, z: number, a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number): void {
  const p = a * x + b * y + c * z;
  const q = d * x + e * y + f * z;
  const r = g * x + h * y + i * z;
  const scale = 1 / (Math.sqrt(p * p + q * q + r * r) || 1);
  out[at] = p * scale;
  out[at + 1] = q * scale;
  out[at + 2] = r * scale;
}

/**
 * `mesh`'s geometry in one merge layout: morphs baked at their influences, then positions, normals and tangents
 * through `bind`; the material's base colour and alpha in `color`; UVs (when `textured`) through `uvOf`; joints
 * remapped through `joints` (skinned) or all on the joint `rigid`.
 */
function bindGeometry(mesh: THREE.Mesh, bind: THREE.Matrix4, joints: number[] | null, rigid: number | null,
  textured: boolean, tangents: boolean, uvOf: UvOf | null): THREE.BufferGeometry {
  const source = mesh.geometry;
  const uv = source.getAttribute("uv");
  const tangent = source.getAttribute("tangent");
  const color = source.getAttribute("color");
  const skinIndex = source.getAttribute("skinIndex");
  const skinWeight = source.getAttribute("skinWeight");
  const count = source.getAttribute("position").count;
  // Faces, age and build (#411, #380) are set once per look: bake them at their weights.
  const positions = morphed(mesh, "position");
  const normals = morphed(mesh, "normal");
  // Every figure on the page runs these loops over thousands of vertices in one task (#1919): plain arithmetic over flat
  // arrays, without three's vectors or an array a vertex.
  const e = bind.elements;
  const m = new THREE.Matrix3().getNormalMatrix(bind).elements;
  for (let at = 0; at < count * 3; at += 3) {
    const x = positions[at]!;
    const y = positions[at + 1]!;
    const z = positions[at + 2]!;
    const w = 1 / (e[3] * x + e[7] * y + e[11] * z + e[15]);
    positions[at] = (e[0] * x + e[4] * y + e[8] * z + e[12]) * w;
    positions[at + 1] = (e[1] * x + e[5] * y + e[9] * z + e[13]) * w;
    positions[at + 2] = (e[2] * x + e[6] * y + e[10] * z + e[14]) * w;
    unit(normals, at, normals[at]!, normals[at + 1]!, normals[at + 2]!, m[0], m[3], m[6], m[1], m[4], m[7], m[2], m[5], m[8]);
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  geometry.setAttribute("normal", new THREE.BufferAttribute(normals, 3));
  if (textured) {
    const uvs = new Float32Array(count * 2);
    const from = uv ? components(uv, 2) : uvs;
    if (uvOf) {
      for (let at = 0; at < count * 2; at += 2) {
        const [s, t] = uvOf(from[at]!, from[at + 1]!);
        uvs[at] = s;
        uvs[at + 1] = t;
      }
    } else if (uv) {
      for (let at = 0; at < count * 2; at++) { uvs[at] = from[at]!; }
    }
    geometry.setAttribute("uv", new THREE.BufferAttribute(uvs, 2));
  }
  if (tangents && tangent) {
    const out = new Float32Array(count * 4);
    const from = components(tangent, 4);
    for (let i = 0, at = 0; i < count; i++, at += 4) {
      unit(out, at, from[at]!, from[at + 1]!, from[at + 2]!, e[0], e[4], e[8], e[1], e[5], e[9], e[2], e[6], e[10]);
      out[at + 3] = from[at + 3]!;
    }
    geometry.setAttribute("tangent", new THREE.BufferAttribute(out, 4));
  }
  const material = mesh.material as THREE.MeshStandardMaterial;
  const { r, g, b } = material.color ?? new THREE.Color(1, 1, 1);
  const alpha = material.opacity ?? 1;
  const colors = new Float32Array(count * 4);
  const size = color?.itemSize === 4 ? 4 : 3;
  const from = color ? components(color, size) : null;
  for (let i = 0, at = 0; i < count; i++, at += 4) {
    colors[at] = from ? from[i * size]! * r : r;
    colors[at + 1] = from ? from[i * size + 1]! * g : g;
    colors[at + 2] = from ? from[i * size + 2]! * b : b;
    colors[at + 3] = from && size === 4 ? from[i * size + 3]! * alpha : alpha;
  }
  geometry.setAttribute("color", new THREE.BufferAttribute(colors, 4));
  const indices = new Uint16Array(count * 4);
  const weights = new Float32Array(count * 4);
  if (joints && skinIndex && skinWeight) {
    const fromIndex = components(skinIndex, 4);
    const fromWeight = components(skinWeight, 4);
    for (let at = 0; at < count * 4; at++) {
      weights[at] = fromWeight[at]!;
      indices[at] = joints[fromIndex[at]!] ?? 0;
    }
  } else {
    for (let at = 0; at < count * 4; at += 4) {
      indices[at] = rigid ?? 0;
      weights[at] = 1;
    }
  }
  geometry.setAttribute("skinIndex", new THREE.BufferAttribute(indices, 4));
  geometry.setAttribute("skinWeight", new THREE.BufferAttribute(weights, 4));
  const index = source.index ? components(source.index, 1) : null;
  const length = source.index?.count ?? count;
  const order = count > 0xffff ? new Uint32Array(length) : new Uint16Array(length);
  for (let i = 0; i < length; i++) { order[i] = index ? index[i]! : i; }
  // A mirrored bind (negative determinant) flips the winding; keep the faces facing out.
  if (bind.determinant() < 0) {
    for (let i = 0; i + 2 < length; i += 3) {
      const second = order[i + 1]!;
      order[i + 1] = order[i + 2]!;
      order[i + 2] = second;
    }
  }
  geometry.setIndex(new THREE.BufferAttribute(order, 1));
  // Its levels of detail (#1735) over the same vertices, wound the same way.
  const levels = source.userData.lodLevels as Uint32Array[] | undefined;
  if (levels && levels.length > 0) { geometry.userData.lodLevels = boundLevels(levels, bind.determinant() < 0); }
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
  for (const proxy of merged.shadows) {
    for (const level of (proxy.userData.shadowGeometry as THREE.BufferGeometry[] | undefined) ?? []) { geometries.add(level); }
  }
  for (const release of merged.baked) { release(); }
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
