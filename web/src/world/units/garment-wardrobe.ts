import * as THREE from "three";
import { LitMaterial } from "@moritzbrantner/three-lighting";
import type { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { garmentWardrobe, type GarmentWardrobeHandle } from "../wasm-runtime";
import { levelGeometries } from "./merged-unit";

/**
 * Players dressed from asset-tooling's humanoid garment library (#1332, #1338 e): the browser side of the one
 * runtime path in `mmorpg_presentation::units::garments`. The page decodes each garment scene once with three.js and
 * hands its primitives to the shared wardrobe (`GarmentWardrobe` in `mmorpg-wasm`), which resolves what a figure
 * wears, merges the garments into one skinned mesh per material family (morphs baked, `TEXCOORD_0` in tiles, a
 * texture layer and colour per vertex) and caches the merge by its appearance key. The page uploads each key's
 * parts once and shares their geometry between every character wearing that look, and draws each family with its
 * texture array: the layer at the vertex's UV, times the vertex's palette colour.
 *
 * The kit is `scripts/fetch-bundles.sh`'s `characters/humanoid.clothing/`; without it players keep the Ranger
 * figures. Presentation only.
 */

/** The kit's directory under `characters/` (`garments::KIT`). */
export const CLOTHING_KIT = "humanoid.clothing";

/** A family's texture arrays (base colour, and normal map when every layer has one) and its material, shared by every character. */
type FamilyLook = { material: THREE.MeshStandardMaterial; array: THREE.Texture; normals: THREE.Texture | null };

/**
 * One key's uploaded parts, shared between the characters wearing it. A part of the approved figure (#1436) has one
 * geometry per level of detail, finest first, all sharing its vertex attributes: only the index differs.
 */
type Uploaded = { parts: { family: string; levels: THREE.BufferGeometry[] }[]; users: number; hidden: string[]; forcesOff: string[]; approved: boolean };

/**
 * A dressed look: its key, the regions and parts it hides, and one mesh per family to add under the model. `approved`:
 * drawn from the approved dressed Ranger (#1436), whose body the model must be cloned from ({@link Wardrobe.approvedBody}).
 */
export type DressedLook = { key: string; hidden: readonly string[]; forcesOff: readonly string[]; meshes: THREE.SkinnedMesh[]; approved: boolean };

/** The approved figure's directory under `characters/` (`garments::approved::DIRECTORY`). */
export const APPROVED_FIGURE = "humanoid.ranger.male.dressed";

/**
 * The approved dressed Ranger (#1436) once its welded LOD0 was verified: its scene as three.js decoded it (the body's
 * visible parts keep their own meshes, the garments merge in the shared wardrobe), the body parts' lower levels by
 * node name and the garments' skin.
 */
type ApprovedFigure = {
  scene: THREE.Object3D;
  /** Per visible body part (its glTF node name), its levels' index arrays below LOD0. */
  levels: Map<string, Uint32Array[]>;
  rig: { joints: string[]; inverses: THREE.Matrix4[] };
  studio: { task: number; revision: number; identity: string };
};


/** The marker a garment family's source material carries for {@link garmentLitMaterial}. */
type GarmentUserData = { garmentArray?: THREE.Texture; garmentNormals?: THREE.Texture | null };

/**
 * The wardrobe: the library's descriptor and scenes, the family texture arrays and the uploaded merges. Scenes and
 * arrays load on first ask (`ready`), so a look draws once what it wears has loaded.
 */
export class Wardrobe {
  readonly #wardrobe: GarmentWardrobeHandle;
  readonly #loader: GLTFLoader;
  readonly #scenes: ReadonlyMap<string, string>;
  readonly #families: readonly { id: string; entry: string; variant: string; textures: string[]; roughness: number; metallic: number }[];
  readonly #loading = new Map<string, Promise<void>>();
  readonly #failed = new Set<string>();
  readonly #looks = new Map<string, FamilyLook>();
  readonly #uploads = new Map<string, Uploaded>();
  /** The garments' shared skin by figure: joint names in palette order and their inverse bind matrices. */
  readonly #rigs = new Map<string, { joints: string[]; inverses: THREE.Matrix4[] }>();

  private constructor(wardrobe: GarmentWardrobeHandle, loader: GLTFLoader, scenes: ReadonlyMap<string, string>, descriptor: Descriptor) {
    this.#wardrobe = wardrobe;
    this.#loader = loader;
    this.#scenes = scenes;
    this.#families = descriptor.families.map((family) => {
      const textures = descriptor.textures.filter((texture) => texture.family === family.id);
      const mean = (pick: (texture: (typeof textures)[number]) => number | undefined, fallback: number) =>
        textures.length === 0 ? fallback : textures.reduce((sum, texture) => sum + (pick(texture) ?? fallback), 0) / textures.length;
      return { id: family.id, entry: family.entry, variant: family.variant ?? "default", textures: family.textures, roughness: mean((t) => t.roughness, 0.9), metallic: mean((t) => t.metallic, 0) };
    });
  }

  /** The wardrobe of the fetched kit, or null (logged) when it was not fetched. */
  static async load(loader: GLTFLoader): Promise<Wardrobe | null> {
    const base = new URL(`${import.meta.env.BASE_URL}characters/${CLOTHING_KIT}/`, window.location.href);
    try {
      const response = await fetch(new URL("manifest.json", base));
      if (!response.ok) { throw new Error(`manifest.json ${response.status}`); }
      type KitAsset = { key: string; variant: string; path: string; attachments?: { name?: string; path?: string }[] };
      const assets = ((await response.json()) as { assets?: KitAsset[] }).assets ?? [];
      const attachment = assets.flatMap((asset) => asset.attachments ?? []).find((item) => item.name === "humanoid-clothing-descriptor");
      if (!attachment?.path) { throw new Error("no humanoid-clothing-descriptor"); }
      const text = await (await fetch(new URL(attachment.path, base))).text();
      const scenes = new Map(assets.map((asset) => [`${asset.key}/${asset.variant}`, new URL(asset.path, base).href]));
      return new Wardrobe(garmentWardrobe(text), loader, scenes, JSON.parse(text) as Descriptor);
    } catch (error) {
      console.info("The humanoid garment library is not available (run scripts/fetch-bundles.sh); players keep the Ranger figures.", error);
      return null;
    }
  }

  /** The approved figure (#1436): undefined until asked or while loading, null when absent or refused. */
  #approved: ApprovedFigure | null | undefined;
  #approving: Promise<void> | null = null;
  /** Each look's answer to "is it the approved figure's exact look", resolved once. */
  readonly #approvedLooks = new Map<string, boolean>();

  /**
   * The approved dressed Ranger's welded LOD0 (`scripts/fetch-bundles.sh`), verified by the shared wardrobe against
   * the integration record compiled into it before anything draws it; without it, or with other bytes, figures in
   * that look keep the library merge, the accepted content before the integration.
   */
  async #loadApproved(): Promise<void> {
    const url = new URL(`${import.meta.env.BASE_URL}characters/${APPROVED_FIGURE}/lod0.glb`, window.location.href);
    try {
      const response = await fetch(url);
      if (!response.ok) { throw new Error(`lod0.glb ${response.status}`); }
      const bytes = await response.arrayBuffer();
      // Refuses any other bytes (a JsError), before three.js decodes them.
      const summary = JSON.parse(this.#wardrobe.setApproved(new Uint8Array(bytes))) as {
        body: string[]; skin: { joints: string[]; inverses: number[] }; studio: ApprovedFigure["studio"];
      };
      const scene = (await this.#loader.parseAsync(bytes, url.href)).scene;
      const levels = new Map<string, Uint32Array[]>();
      for (const node of summary.body) {
        const mesh = scene.getObjectByName(THREE.PropertyBinding.sanitizeNodeName(node));
        if (!(mesh instanceof THREE.Mesh)) { throw new Error(`the approved figure has no mesh ${node}`); }
        const lower: Uint32Array[] = [];
        for (let level = 1; ; level++) {
          let answer: Uint32Array;
          try { answer = this.#wardrobe.approvedBodyLevel(node, level); } catch { break; }
          // The first number is LOD0's index count: three.js decoded the same primitive.
          if (answer[0] !== mesh.geometry.index?.count) { throw new Error(`${node} decoded with other indices than the approved figure's`); }
          lower.push(answer.slice(1));
        }
        levels.set(node, lower);
      }
      const inverses = Array.from({ length: summary.skin.joints.length }, (_, i) => new THREE.Matrix4().fromArray(summary.skin.inverses, i * 16));
      this.#approved = { scene, levels, rig: { joints: summary.skin.joints, inverses }, studio: summary.studio };
      console.info(`Drawing the approved dressed Ranger (Production Studio task ${summary.studio.task} revision ${summary.studio.revision}).`);
    } catch (error) {
      this.#approved = null;
      console.info("The approved dressed Ranger LOD figure is not available or not the approved bytes; that look keeps the library merge.", error);
    }
  }

  /** Whether the look is the approved figure's exact look (#1436). */
  approvedLook(figure: Sex, classId: string, drops: readonly number[], hat: string | undefined): boolean {
    const look = `${figure}|${classId}|${drops.join(",")}|${hat ?? ""}`;
    let approved = this.#approvedLooks.get(look);
    if (approved === undefined) {
      approved = this.#wardrobe.approvedLook(figure, classId, Uint32Array.from(drops), hat);
      this.#approvedLooks.set(look, approved);
    }
    return approved;
  }

  /** The approved figure's scene and its body parts' levels, once verified (#1436); null otherwise. */
  approvedBody(): Pick<ApprovedFigure, "scene" | "levels"> | null {
    return this.#approved ?? null;
  }

  /**
   * The level of detail each approved figure draws this frame, in one call (#1436): its camera `distances` (metres) and
   * last frame's level (`previous`, 255 for none) under a vertical field of view of `fovY` radians and the LOD `bias`.
   */
  levels(distances: Float64Array, previous: Uint8Array, fovY: number, bias: number): Uint8Array {
    return this.#wardrobe.approvedLevels(distances, previous, fovY, bias);
  }

  /** Each look's scenes, resolved once (asked every frame per player). */
  readonly #lookScenes = new Map<string, string[]>();
  /** The looks whose scenes and arrays have all loaded. */
  readonly #readyLooks = new Set<string>();

  /** The garment scenes (`entry/variant`) a look wears: empty when its class is not in the library. */
  scenesFor(figure: Sex, classId: string, drops: readonly number[], hat: string | undefined): string[] {
    const look = `${figure}|${classId}|${drops.join(",")}|${hat ?? ""}`;
    let scenes = this.#lookScenes.get(look);
    if (!scenes) {
      scenes = this.#wardrobe.scenesFor(figure, classId, Uint32Array.from(drops), hat);
      this.#lookScenes.set(look, scenes);
    }
    return scenes;
  }

  /**
   * Whether every scene and family array the look wears has loaded; the first ask starts them. False for good
   * when one failed: the look then keeps its Ranger figure.
   */
  ready(figure: Sex, classId: string, drops: readonly number[], hat: string | undefined): boolean {
    const look = `${figure}|${classId}|${drops.join(",")}|${hat ?? ""}`;
    if (this.#readyLooks.has(look)) { return true; }
    const scenes = this.scenesFor(figure, classId, drops, hat);
    if (scenes.length === 0) { return false; }
    // The approved figure's look (#1436) waits for it; once it is in, the library's own scenes are not needed.
    let wanted = scenes;
    if (this.approvedLook(figure, classId, drops, hat)) {
      this.#approving ??= this.#loadApproved();
      if (this.#approved === undefined) { return false; }
      if (this.#approved !== null) { wanted = []; }
    }
    let ready = true;
    for (const id of [...wanted, ...this.#families.map((family) => `${family.entry}/${family.variant}`)]) {
      if (this.#failed.has(id)) { return false; }
      if (!this.#loading.has(id)) { this.#loading.set(id, this.#load(id, figure)); }
      if (!this.#done.has(id)) { ready = false; }
    }
    if (ready) { this.#readyLooks.add(look); }
    return ready;
  }

  /**
   * Whether the look has nothing left to load (#1459): it is {@link ready}, or it never will be because a scene it
   * wears failed or its class is not in the library. The first ask starts it like `ready`.
   */
  settled(figure: Sex, classId: string, drops: readonly number[], hat: string | undefined): boolean {
    if (this.ready(figure, classId, drops, hat)) { return true; }
    const scenes = this.scenesFor(figure, classId, drops, hat);
    return scenes.length === 0 || [...scenes, ...this.#families.map((family) => `${family.entry}/${family.variant}`)].some((id) => this.#failed.has(id));
  }

  readonly #done = new Set<string>();

  async #load(id: string, figure: Sex): Promise<void> {
    try {
      const url = this.#scenes.get(id);
      if (!url) { throw new Error(`the kit has no ${id}`); }
      const scene = (await this.#loader.loadAsync(url)).scene;
      const family = this.#families.find((each) => `${each.entry}/${each.variant}` === id);
      if (family) {
        this.#looks.set(family.id, familyLook(scene, family));
      } else {
        this.#addScene(id, scene, figure);
      }
      this.#done.add(id);
    } catch (error) {
      this.#failed.add(id);
      console.warn(`The garment library's ${id} failed to load; players keep the Ranger figures.`, error);
    }
  }

  /** Hands each skinned primitive of scene `id` to the shared wardrobe, and the garments' skin to the rig. */
  #addScene(id: string, scene: THREE.Object3D, figure: Sex): void {
    const [entry, variant] = id.split("/") as [string, string];
    scene.updateMatrixWorld(true);
    scene.traverse((object) => {
      if (!(object instanceof THREE.SkinnedMesh)) { return; }
      const geometry = object.geometry;
      const joints = object.skeleton.bones.map((bone) => bone.name);
      if (!this.#rigs.has(figure)) {
        this.#rigs.set(figure, { joints, inverses: object.skeleton.boneInverses.map((inverse) => inverse.clone()) });
        this.#wardrobe.setRig(figure, joints);
      }
      const targets = Object.entries(object.morphTargetDictionary ?? {}).sort(([, a], [, b]) => a - b).map(([name]) => name);
      const morphPositions = geometry.morphAttributes.position ?? [];
      const morphNormals = geometry.morphAttributes.normal ?? [];
      const material = Array.isArray(object.material) ? object.material[0]! : object.material;
      this.#wardrobe.addPrimitive(entry, variant, object.name, material.name,
        joints, floats(geometry.getAttribute("position")), floats(geometry.getAttribute("normal")), floats(geometry.getAttribute("uv")),
        jointIndices(geometry.getAttribute("skinIndex")), floats(geometry.getAttribute("skinWeight")),
        indices(geometry),
        targets, concat(morphPositions), morphNormals.length === morphPositions.length ? concat(morphNormals) : new Float32Array(0));
    });
  }

  /**
   * Dresses `model` (a clone of the body `figure`) as class `classId` with the armour `drops` (catalog item ids)
   * equipped under headwear `hat` (the viewer's choice, or undefined for everyone else), shaped by `morphs`: the
   * family meshes, bound to the model's own bones, and what they hide. Null when the look is not in the library or
   * not loaded (see {@link ready}).
   */
  dress(model: THREE.Object3D, figure: Sex, classId: string, drops: readonly number[], hat: string | undefined, morphs: Readonly<Record<string, number>>): DressedLook | null {
    if (!this.ready(figure, classId, drops, hat)) { return null; }
    const answer = this.#wardrobe.dress(figure, classId, Uint32Array.from(drops), hat, JSON.stringify(morphs));
    if (answer === undefined) { return null; }
    const dressed = JSON.parse(answer) as {
      key: string; hidden: string[]; forcesOff: string[]; approved: boolean; parts: { family: string; layer: number | null; levels: number }[];
    };
    // The approved figure's garments are skinned as it welded them (#1436); the library's as its scenes are.
    const rig = dressed.approved ? this.#approved?.rig : this.#rigs.get(figure);
    if (!rig) { return null; }
    let uploaded = this.#uploads.get(dressed.key);
    if (!uploaded) {
      uploaded = {
        parts: dressed.parts.map(({ family, levels }, i) => {
          const geometry = this.#geometry(dressed.key, i);
          const lower = Array.from({ length: levels }, (_, level) => this.#wardrobe.partLevelIndices(dressed.key, i, level + 1));
          return { family, levels: levelGeometries(geometry, lower) };
        }),
        users: 0, hidden: dressed.hidden, forcesOff: dressed.forcesOff, approved: dressed.approved,
      };
      this.#uploads.set(dressed.key, uploaded);
    }
    uploaded.users += 1;
    const bones = rig.joints.map((name) => {
      const bone = model.getObjectByName(name);
      if (!bone) { throw new Error(`The body has no joint ${name} the garments are skinned to.`); }
      return bone as THREE.Bone;
    });
    const skeleton = new THREE.Skeleton(bones, rig.inverses);
    const meshes = uploaded.parts.map(({ family, levels }) => {
      const look = this.#looks.get(family);
      if (!look) { throw new Error(`The garment library has no ${family} textures.`); }
      const mesh = new THREE.SkinnedMesh(levels[0]!, look.material);
      mesh.name = `garments:${family}`;
      mesh.userData.sharedGeometry = true;
      // Its levels of detail (#1436): the unit draws one of them a frame, chosen by its camera distance.
      if (levels.length > 1) { mesh.userData.levels = levels; }
      mesh.bind(skeleton, new THREE.Matrix4());
      return mesh;
    });
    for (const mesh of meshes) { model.add(mesh); }
    return { key: dressed.key, hidden: uploaded.hidden, forcesOff: uploaded.forcesOff, meshes, approved: uploaded.approved };
  }

  /** Lets go of one character's look `key`: the last one frees its geometry and the shared merge. */
  release(key: string): void {
    const uploaded = this.#uploads.get(key);
    if (!uploaded) { return; }
    uploaded.users -= 1;
    if (uploaded.users > 0) { return; }
    for (const { levels } of uploaded.parts) { for (const geometry of levels) { geometry.dispose(); } }
    this.#uploads.delete(key);
    this.#wardrobe.release(key);
  }

  /** The cache's counters, for the work evidence and the profile. */
  work(): { hits: number; merges: number; evictions: number; cached: number } {
    return JSON.parse(this.#wardrobe.work()) as { hits: number; merges: number; evictions: number; cached: number };
  }

  #geometry(key: string, part: number): THREE.BufferGeometry {
    const geometry = new THREE.BufferGeometry();
    const wardrobe = this.#wardrobe;
    geometry.setAttribute("position", new THREE.BufferAttribute(wardrobe.partFloats(key, part, "position"), 3));
    geometry.setAttribute("normal", new THREE.BufferAttribute(wardrobe.partFloats(key, part, "normal"), 3));
    geometry.setAttribute("tangent", new THREE.BufferAttribute(wardrobe.partFloats(key, part, "tangent"), 4));
    geometry.setAttribute("uv", new THREE.BufferAttribute(wardrobe.partFloats(key, part, "uv"), 2));
    geometry.setAttribute("color", new THREE.BufferAttribute(wardrobe.partFloats(key, part, "color"), 3));
    geometry.setAttribute("garmentLayer", new THREE.BufferAttribute(wardrobe.partFloats(key, part, "layer"), 1));
    geometry.setAttribute("skinIndex", new THREE.Uint16BufferAttribute(wardrobe.partJoints(key, part), 4));
    geometry.setAttribute("skinWeight", new THREE.BufferAttribute(wardrobe.partFloats(key, part, "weight"), 4));
    geometry.setIndex(new THREE.BufferAttribute(wardrobe.partIndices(key, part), 1));
    geometry.computeBoundingSphere();
    geometry.computeBoundingBox();
    return geometry;
  }
}

type Sex = "male" | "female";

type Descriptor = {
  families: { id: string; entry: string; variant?: string; textures: string[] }[];
  textures: { id: string; family: string; roughness?: number; metallic?: number }[];
};

/** `attribute` as plain floats: quantized or interleaved glTF attributes read through three's accessors. */
function floats(attribute: THREE.BufferAttribute | THREE.InterleavedBufferAttribute | undefined): Float32Array {
  if (!attribute) { return new Float32Array(0); }
  if (attribute instanceof THREE.BufferAttribute && attribute.array instanceof Float32Array && !attribute.normalized) {
    return attribute.array;
  }
  const out = new Float32Array(attribute.count * attribute.itemSize);
  for (let i = 0; i < attribute.count; i += 1) {
    for (let c = 0; c < attribute.itemSize; c += 1) { out[i * attribute.itemSize + c] = attribute.getComponent(i, c); }
  }
  return out;
}

function jointIndices(attribute: THREE.BufferAttribute | THREE.InterleavedBufferAttribute | undefined): Uint16Array {
  if (!attribute) { return new Uint16Array(0); }
  const out = new Uint16Array(attribute.count * 4);
  for (let i = 0; i < attribute.count; i += 1) {
    for (let c = 0; c < 4; c += 1) { out[i * 4 + c] = attribute.getComponent(i, c); }
  }
  return out;
}

function indices(geometry: THREE.BufferGeometry): Uint32Array {
  const index = geometry.getIndex();
  if (!index) { return Uint32Array.from({ length: geometry.getAttribute("position").count }, (_, i) => i); }
  return Uint32Array.from(index.array as ArrayLike<number>);
}

function concat(attributes: readonly (THREE.BufferAttribute | THREE.InterleavedBufferAttribute)[]): Float32Array {
  const parts = attributes.map(floats);
  const out = new Float32Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

/**
 * A family's texture arrays from its textures entry: one quad per texture whose material is named after it, its base
 * colour and normal maps a layer each (KTX2, all of one format), stacked level by level into one compressed array
 * texture per map. The normal array is left out (and the family drawn without one) when a layer has no normal map.
 */
function familyLook(scene: THREE.Object3D, family: { id: string; textures: string[]; roughness: number; metallic: number }): FamilyLook {
  const maps = new Map<string, THREE.MeshStandardMaterial>();
  scene.traverse((object) => {
    if (!(object instanceof THREE.Mesh)) { return; }
    const material = object.material as THREE.MeshStandardMaterial;
    if (material.map) { maps.set(material.name, material); }
  });
  const sources = family.textures.map((id) => {
    const source = maps.get(id);
    if (!source?.map) { throw new Error(`The ${family.id} textures have no ${id}.`); }
    return source;
  });
  const array = textureArray(sources.map((source) => source.map!));
  const normalMaps = sources.map((source) => source.normalMap);
  const normals = normalMaps.every((map) => map !== null) ? textureArray(normalMaps as THREE.Texture[]) : null;
  const material = new THREE.MeshStandardMaterial({ name: `garments.${family.id}`, vertexColors: true, roughness: family.roughness, metalness: family.metallic });
  // `LitMaterial.fromGltf` turns a normal map on from the source's: the patched shader samples it as the array.
  material.normalMap = normals;
  (material.userData as GarmentUserData).garmentArray = array;
  (material.userData as GarmentUserData).garmentNormals = normals;
  return { material, array, normals };
}

/** `layers` (equal size and format) as one array texture, level by level. */
function textureArray(layers: readonly THREE.Texture[]): THREE.Texture {
  const [first] = layers;
  if (!first) { throw new Error("A garment family has no textures."); }
  const compressed = layers.every((layer) => layer instanceof THREE.CompressedTexture);
  if (compressed) {
    const sources = layers as readonly THREE.CompressedTexture[];
    const head = sources[0]!;
    if (sources.some((layer) => layer.format !== head.format || layer.mipmaps.length !== head.mipmaps.length)) {
      throw new Error("A garment family's textures differ in format.");
    }
    const mipmaps = head.mipmaps.map((level, i) => {
      const data = new Uint8Array(sources.reduce((sum, layer) => sum + (layer.mipmaps[i]!.data as Uint8Array).byteLength, 0));
      let at = 0;
      for (const layer of sources) {
        const bytes = layer.mipmaps[i]!.data as Uint8Array;
        data.set(bytes, at);
        at += bytes.byteLength;
      }
      return { data, width: level.width, height: level.height };
    });
    const array = new THREE.CompressedArrayTexture(mipmaps, head.mipmaps[0]!.width, head.mipmaps[0]!.height, sources.length, head.format, head.type);
    array.colorSpace = head.colorSpace;
    array.wrapS = array.wrapT = THREE.RepeatWrapping;
    array.minFilter = head.mipmaps.length > 1 ? THREE.LinearMipmapLinearFilter : THREE.LinearFilter;
    array.magFilter = THREE.LinearFilter;
    array.generateMipmaps = false;
    array.anisotropy = 4;
    array.needsUpdate = true;
    return array;
  }
  // Decoded images (a renderer without KTX2 support): drawn into one RGBA array.
  const width = (first.image as { width: number }).width;
  const height = (first.image as { height: number }).height;
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) { throw new Error("No 2D canvas for the garment textures."); }
  const data = new Uint8Array(width * height * 4 * layers.length);
  layers.forEach((layer, i) => {
    context.clearRect(0, 0, width, height);
    context.drawImage(layer.image as CanvasImageSource, 0, 0, width, height);
    data.set(context.getImageData(0, 0, width, height).data, i * width * height * 4);
  });
  const array = new THREE.DataArrayTexture(data, width, height, layers.length);
  array.colorSpace = first.colorSpace;
  array.wrapS = array.wrapT = THREE.RepeatWrapping;
  array.minFilter = THREE.LinearMipmapLinearFilter;
  array.generateMipmaps = true;
  array.needsUpdate = true;
  return array;
}

/** Whether `material` is a garment family's (from {@link Wardrobe.dress}). */
export function isGarmentMaterial(material: THREE.Material): boolean {
  return (material.userData as GarmentUserData).garmentArray !== undefined;
}

/**
 * A unit's own `LitMaterial` for a garment family: the family's texture array sampled at the vertex's layer and UV
 * (in tiles), times the vertex's palette colour (`vColor`), and its normal array at the same layer and UV applied in
 * the merge's tangent frame (`tangent`), lit like any other.
 */
export function garmentLitMaterial(source: THREE.Material): LitMaterial {
  const { garmentArray: array, garmentNormals: normals } = source.userData as GarmentUserData;
  const material = LitMaterial.fromGltf(source);
  if (!array) { return material; }
  (material as unknown as THREE.ShaderMaterial).uniforms.garmentAlbedo = { value: array };
  material.onBeforeCompile = (shader) => {
    shader.vertexShader = replaced(shader.vertexShader, "void main() {", `in float garmentLayer;
flat out float vGarmentLayer;
void main() {
    vGarmentLayer = garmentLayer;`);
    shader.fragmentShader = replaced(replaced(shader.fragmentShader, "MaterialSample sampleMaterial() {", `flat in float vGarmentLayer;
uniform highp sampler2DArray garmentAlbedo;
MaterialSample sampleMaterial() {`), "    m.baseColor = vColor * baseColor;", `    m.baseColor = vColor * baseColor;
    m.baseColor.rgb *= texture(garmentAlbedo, vec3(vUv, vGarmentLayer)).rgb;`);
    if (normals) {
      // `normalMapTexture` (bound to the normal array by `fromGltf`) becomes the family's array, read at the layer.
      shader.fragmentShader = replaced(replaced(shader.fragmentShader, "uniform sampler2D normalMapTexture;", "uniform highp sampler2DArray normalMapTexture;"),
        "texture(normalMapTexture, vUv)", "texture(normalMapTexture, vec3(vUv, vGarmentLayer))");
    }
  };
  material.customProgramCacheKey = () => (normals ? "garment-array-normals" : "garment-array");
  return material;
}

/** `source` with its one `from` replaced; throws when three-lighting's shader no longer has it. */
function replaced(source: string, from: string, to: string): string {
  if (!source.includes(from)) { throw new Error(`The garment shader patch expected \`${from}\` in LitMaterial's shader.`); }
  return source.replace(from, to);
}
