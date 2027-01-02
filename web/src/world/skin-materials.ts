import * as THREE from "three";
import { LitMaterial } from "@moritzbrantner/three-lighting";
import { clone as cloneSkinned } from "three/examples/jsm/utils/SkeletonUtils.js";

/**
 * One draw per skin instead of one per material (#1420). three's glTF loader turns each primitive of a skinned mesh
 * into its own `SkinnedMesh`, so an ambient animal with a coat, a belly, eyes and a nose drew four to eight times a
 * frame: Greyhaven's starting fields spent about 170 of their 690 draw calls on animals. The primitives of one skin
 * differ only in their material's factors and base colour texture, so they merge into one geometry whose vertices carry
 * what their material set: its base colour factor (times the vertex colour), its roughness and its texture as a layer
 * of one array texture (none for a plain material). The merged material samples the layer at the same UV with the same
 * sampler, so every fragment is lit with the inputs it had before.
 *
 * Only primitives that can be merged without changing a fragment merge: opaque, one-sided or two-sided alike, the same
 * metalness, no emissive, normal, roughness or occlusion texture, no morph targets, and base colour textures of one
 * size and sampler. Anything else stays as it was. Presentation only.
 */

/** The vertex inputs the merged material reads beside three's. */
const LAYER = "skinLayer";
const ROUGHNESS = "skinRoughness";

/** What a primitive's material sets, as the merge carries it per vertex. */
type Source = { mesh: THREE.SkinnedMesh; material: THREE.MeshStandardMaterial };

/** How many draws the merges in `root` removed, for the work evidence. */
export type SkinMerge = { meshesBefore: number; meshesAfter: number };

/**
 * Merges, in place, each set of sibling skinned meshes under `root` bound to the same skeleton and bind matrix whose
 * materials can merge (above) into one `SkinnedMesh` with one `LitMaterial`. Run it on a template the clones are made
 * from: their geometry, material and array texture are then shared.
 */
export function mergeSkinMaterials(root: THREE.Object3D): SkinMerge {
  const byParent = new Map<THREE.Object3D, THREE.SkinnedMesh[]>();
  let meshesBefore = 0;
  root.traverse((object) => {
    const mesh = object as THREE.SkinnedMesh;
    if (!mesh.isSkinnedMesh) { return; }
    meshesBefore += 1;
    if (!mesh.parent) { return; }
    const siblings = byParent.get(mesh.parent) ?? [];
    siblings.push(mesh);
    byParent.set(mesh.parent, siblings);
  });
  let meshesAfter = meshesBefore;
  for (const [parent, meshes] of byParent) {
    // Partitioned by skin: the same skeleton (bones and inverses) and bind matrix.
    const skins: THREE.SkinnedMesh[][] = [];
    for (const mesh of meshes) {
      const skin = skins.find(([first]) => sameSkin(first!, mesh));
      if (skin) { skin.push(mesh); } else { skins.push([mesh]); }
    }
    for (const skin of skins) {
      const sources = mergeable(skin);
      if (!sources) { continue; }
      const merged = mergedMesh(sources);
      for (const mesh of skin) { parent.remove(mesh); }
      parent.add(merged);
      meshesAfter -= skin.length - 1;
    }
  }
  return { meshesBefore, meshesAfter };
}

function sameSkin(a: THREE.SkinnedMesh, b: THREE.SkinnedMesh): boolean {
  if (!a.bindMatrix.equals(b.bindMatrix) || a.bindMode !== b.bindMode) { return false; }
  if (!a.position.equals(b.position) || !a.quaternion.equals(b.quaternion) || !a.scale.equals(b.scale)) { return false; }
  const [x, y] = [a.skeleton, b.skeleton];
  if (x === y) { return true; }
  if (x.bones.length !== y.bones.length) { return false; }
  for (let index = 0; index < x.bones.length; index += 1) {
    if (x.bones[index] !== y.bones[index] || !x.boneInverses[index]!.equals(y.boneInverses[index]!)) { return false; }
  }
  return true;
}

/** The skin's meshes and materials when they can merge without changing a fragment; null otherwise. */
function mergeable(skin: readonly THREE.SkinnedMesh[]): Source[] | null {
  if (skin.length < 2) { return null; }
  const sources: Source[] = [];
  for (const mesh of skin) {
    const material = mesh.material;
    if (Array.isArray(material) || !(material instanceof THREE.MeshStandardMaterial)) { return null; }
    if (material.transparent || material.alphaTest > 0 || material.opacity !== 1) { return null; }
    if (material.normalMap || material.roughnessMap || material.metalnessMap || material.aoMap || material.emissiveMap) { return null; }
    if (material.emissive.r !== 0 || material.emissive.g !== 0 || material.emissive.b !== 0) { return null; }
    const geometry = mesh.geometry;
    if (Object.keys(geometry.morphAttributes).length > 0 || !geometry.attributes.position || !geometry.attributes.normal) { return null; }
    if (!geometry.attributes.skinIndex || !geometry.attributes.skinWeight || geometry.attributes.tangent) { return null; }
    if (material.map && !geometry.attributes.uv) { return null; }
    if (geometry.groups.length > 1) { return null; }
    sources.push({ mesh, material });
  }
  const head = sources[0]!.material;
  if (sources.some(({ material }) => material.side !== head.side || material.metalness !== head.metalness
    || (material as THREE.MeshPhysicalMaterial).isMeshPhysicalMaterial)) {
    return null;
  }
  const maps = sources.map(({ material }) => material.map).filter((map): map is THREE.Texture => map !== null);
  const [map] = maps;
  if (map && maps.some((other) => !sameSampling(map, other))) { return null; }
  return sources;
}

/** Whether `a` and `b` are sampled alike: size, colour space, wrapping, filters and mipmaps. */
function sameSampling(a: THREE.Texture, b: THREE.Texture): boolean {
  const size = (texture: THREE.Texture) => texture.image as { width?: number; height?: number } | null;
  return !!size(a)?.width && size(a)!.width === size(b)?.width && size(a)!.height === size(b)?.height
    && !(a as THREE.CompressedTexture).isCompressedTexture && !(b as THREE.CompressedTexture).isCompressedTexture
    && a.colorSpace === b.colorSpace && a.wrapS === b.wrapS && a.wrapT === b.wrapT && a.minFilter === b.minFilter
    && a.magFilter === b.magFilter && a.generateMipmaps === b.generateMipmaps && a.anisotropy === b.anisotropy
    && !a.flipY && !b.flipY && a.channel === b.channel && a.offset.equals(b.offset) && a.repeat.equals(b.repeat)
    && a.rotation === b.rotation && a.center.equals(b.center);
}

/** One `SkinnedMesh` drawing every source: their vertices, each with its material's colour, roughness and layer. */
function mergedMesh(sources: readonly Source[]): THREE.SkinnedMesh {
  const images: THREE.Texture[] = [];
  const layerOf = (map: THREE.Texture | null): number => {
    if (!map) { return -1; }
    const at = images.findIndex((texture) => texture.image === map.image);
    if (at >= 0) { return at; }
    images.push(map);
    return images.length - 1;
  };
  const layers = sources.map(({ material }) => layerOf(material.map));
  let vertices = 0;
  let indices = 0;
  for (const { mesh } of sources) {
    vertices += mesh.geometry.attributes.position!.count;
    indices += mesh.geometry.index ? mesh.geometry.index.count : mesh.geometry.attributes.position!.count;
  }
  const position = new Float32Array(vertices * 3);
  const normal = new Float32Array(vertices * 3);
  const uv = new Float32Array(vertices * 2);
  const skinIndex = new Uint16Array(vertices * 4);
  const skinWeight = new Float32Array(vertices * 4);
  const color = new Float32Array(vertices * 4);
  const layer = new Float32Array(vertices);
  const roughness = new Float32Array(vertices);
  const index = vertices > 65_535 ? new Uint32Array(indices) : new Uint16Array(indices);
  let v = 0;
  let i = 0;
  sources.forEach(({ mesh, material }, source) => {
    const g = mesh.geometry;
    const p = g.attributes.position!, n = g.attributes.normal!, t = g.attributes.uv, j = g.attributes.skinIndex!, w = g.attributes.skinWeight!;
    const c = g.attributes.color;
    const { r, g: green, b } = material.color;
    for (let k = 0; k < p.count; k += 1) {
      const at = v + k;
      position.set([p.getX(k), p.getY(k), p.getZ(k)], at * 3);
      normal.set([n.getX(k), n.getY(k), n.getZ(k)], at * 3);
      if (t) { uv.set([t.getX(k), t.getY(k)], at * 2); }
      skinIndex.set([j.getX(k), j.getY(k), j.getZ(k), j.getW(k)], at * 4);
      skinWeight.set([w.getX(k), w.getY(k), w.getZ(k), w.getW(k)], at * 4);
      // Bevy: the vertex colour times the material's; the merged material's own factor is white.
      const [cr, cg, cb, ca] = c ? [c.getX(k), c.getY(k), c.getZ(k), c.itemSize > 3 ? c.getW(k) : 1] : [1, 1, 1, 1];
      color.set([cr * r, cg * green, cb * b, ca * material.opacity], at * 4);
      layer[at] = layers[source]!;
      roughness[at] = material.roughness;
    }
    if (g.index) {
      for (let k = 0; k < g.index.count; k += 1) { index[i + k] = g.index.getX(k) + v; }
      i += g.index.count;
    } else {
      for (let k = 0; k < p.count; k += 1) { index[i + k] = v + k; }
      i += p.count;
    }
    v += p.count;
  });
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(position, 3));
  geometry.setAttribute("normal", new THREE.BufferAttribute(normal, 3));
  geometry.setAttribute("uv", new THREE.BufferAttribute(uv, 2));
  geometry.setAttribute("skinIndex", new THREE.Uint16BufferAttribute(skinIndex, 4));
  geometry.setAttribute("skinWeight", new THREE.BufferAttribute(skinWeight, 4));
  geometry.setAttribute("color", new THREE.BufferAttribute(color, 4));
  geometry.setAttribute(LAYER, new THREE.BufferAttribute(layer, 1));
  geometry.setAttribute(ROUGHNESS, new THREE.BufferAttribute(roughness, 1));
  geometry.setIndex(new THREE.BufferAttribute(index, 1));
  const head = sources[0]!;
  geometry.name = sources.map(({ mesh }) => mesh.geometry.name || mesh.name).join("+");
  const material = mergedMaterial(head.material, images.length > 0 ? textureArray(images) : null);
  material.name = sources.map(({ material }) => material.name).join("+");
  const merged = new THREE.SkinnedMesh(geometry, material);
  merged.name = head.mesh.name;
  merged.position.copy(head.mesh.position);
  merged.quaternion.copy(head.mesh.quaternion);
  merged.scale.copy(head.mesh.scale);
  merged.matrixAutoUpdate = head.mesh.matrixAutoUpdate;
  merged.castShadow = sources.some(({ mesh }) => mesh.castShadow);
  merged.receiveShadow = head.mesh.receiveShadow;
  merged.frustumCulled = head.mesh.frustumCulled;
  merged.renderOrder = head.mesh.renderOrder;
  merged.visible = head.mesh.visible;
  merged.userData = { ...head.mesh.userData };
  merged.updateMatrix();
  merged.bindMode = head.mesh.bindMode;
  merged.bind(head.mesh.skeleton, head.mesh.bindMatrix.clone());
  return merged;
}

/**
 * The merged `LitMaterial`: `LitMaterial.fromGltf`'s for the head material, with white factors, the vertex's roughness,
 * and the base colour texture at the vertex's layer (none below 0). Sampled for every fragment, so the implicit
 * derivatives along a seam between two of the merged materials are the same as either's own.
 */
function mergedMaterial(head: THREE.MeshStandardMaterial, array: THREE.Texture | null): LitMaterial {
  const material = new LitMaterial({
    baseColor: [1, 1, 1], alpha: 1, metallic: head.metalness, perceptualRoughness: 1,
    alphaMode: "opaque", doubleSided: head.side === THREE.DoubleSide,
  });
  if (array) { (material as unknown as THREE.ShaderMaterial).uniforms.skinAlbedo = { value: array }; }
  material.onBeforeCompile = (shader) => {
    shader.vertexShader = replaced(shader.vertexShader, "void main() {", `in float ${LAYER};
in float ${ROUGHNESS};
flat out float vSkinLayer;
flat out float vSkinRoughness;
void main() {
    vSkinLayer = ${LAYER};
    vSkinRoughness = ${ROUGHNESS};`);
    shader.fragmentShader = replaced(shader.fragmentShader, "MaterialSample sampleMaterial() {", `flat in float vSkinLayer;
flat in float vSkinRoughness;
${array ? "uniform highp sampler2DArray skinAlbedo;\n" : ""}MaterialSample sampleMaterial() {`);
    shader.fragmentShader = replaced(shader.fragmentShader, "    m.baseColor = vColor * baseColor;", array
      ? `    m.baseColor = vColor * baseColor;
    vec4 skinTexel = texture(skinAlbedo, vec3(vUv, max(vSkinLayer, 0.0)));
    if (vSkinLayer >= 0.0) { m.baseColor *= skinTexel; }`
      : "    m.baseColor = vColor * baseColor;");
    shader.fragmentShader = replaced(shader.fragmentShader, "    m.perceptualRoughness = perceptualRoughness;", "    m.perceptualRoughness = vSkinRoughness;");
  };
  material.customProgramCacheKey = () => (array ? "skin-materials-array" : "skin-materials");
  return material;
}

/** `layers` (decoded images of one size) as one RGBA array texture, sampled as the first. */
function textureArray(layers: readonly THREE.Texture[]): THREE.Texture {
  const first = layers[0]!;
  const width = (first.image as { width: number }).width;
  const height = (first.image as { height: number }).height;
  const bytes = width * height * 4;
  const data = new Uint8Array(bytes * layers.length);
  let context: CanvasRenderingContext2D | null = null;
  layers.forEach((layer, index) => {
    // A data texture's RGBA bytes as they are; a decoded image (glTF's) drawn and read back, top row first as WebGL
    // uploads it.
    const own = (layer.image as { data?: unknown }).data;
    if (own instanceof Uint8Array && own.length === bytes) {
      data.set(own, index * bytes);
      return;
    }
    if (!context) {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      context = canvas.getContext("2d", { willReadFrequently: true });
      if (!context) { throw new Error("No 2D canvas for the merged skin textures."); }
    }
    context.clearRect(0, 0, width, height);
    context.drawImage(layer.image as CanvasImageSource, 0, 0, width, height);
    data.set(context.getImageData(0, 0, width, height).data, index * bytes);
  });
  const array = new THREE.DataArrayTexture(data, width, height, layers.length);
  array.colorSpace = first.colorSpace;
  array.wrapS = first.wrapS;
  array.wrapT = first.wrapT;
  array.minFilter = first.minFilter;
  array.magFilter = first.magFilter;
  array.anisotropy = first.anisotropy;
  array.generateMipmaps = first.generateMipmaps;
  array.needsUpdate = true;
  return array;
}

/**
 * `source` with every `from` replaced: LitMaterial's shader repeats a line in the branches its defines choose between.
 * Throws when three-lighting's shader no longer has it.
 */
function replaced(source: string, from: string, to: string): string {
  if (!source.includes(from)) { throw new Error(`The merged skin shader expected \`${from}\` in LitMaterial's shader.`); }
  return source.replaceAll(from, to);
}

const templates = new WeakMap<THREE.Object3D, THREE.Object3D>();

/**
 * A retained species scene's merged template, made once per scene: a skinned clone of it (the retained scene stays
 * untouched) with its skins merged. Animals are skinned clones of the template.
 */
export function mergedTemplate(scene: THREE.Object3D): THREE.Object3D {
  let template = templates.get(scene);
  if (!template) {
    template = cloneSkinned(scene);
    mergeSkinMaterials(template);
    boundSkins(template);
    templates.set(scene, template);
  }
  return template;
}

/** How far a species' clips reach beyond its rest pose, as a factor of that pose's radius. */
const CLIP_REACH = 1.5;

/**
 * Gives `root`'s skins the bounds their clones copy: the whole animal's at rest, skinned once per species as it loads, with
 * room for the clips. Left to three, each clone skinned all its vertices on the CPU in the frame that first tested it
 * (18 ms of Greyhaven's first, #1919) and kept the bounds of whatever pose that was. A skin's own bounds do not serve: the
 * stag's antlers drop with its head when it eats, further than they are wide.
 */
function boundSkins(root: THREE.Object3D): void {
  root.updateMatrixWorld(true);
  const skins: THREE.SkinnedMesh[] = [];
  root.traverse((object) => { if ((object as THREE.SkinnedMesh).isSkinnedMesh) { skins.push(object as THREE.SkinnedMesh); } });
  const whole = new THREE.Sphere().makeEmpty();
  for (const skin of skins) {
    skin.computeBoundingSphere();
    whole.union(skin.boundingSphere!.applyMatrix4(skin.matrixWorld));
  }
  whole.radius *= CLIP_REACH;
  for (const skin of skins) { skin.boundingSphere!.copy(whole).applyMatrix4(skin.matrixWorld.clone().invert()); }
}
