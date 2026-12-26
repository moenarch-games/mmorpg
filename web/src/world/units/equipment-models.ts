import * as THREE from "three";
import type { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { retrying, type GltfSource } from "./retried-loads";

/**
 * The one loader of the `humanoid-equipment` release's item models (asset-tooling #517, fetched by
 * `scripts/fetch-bundles.sh` into `characters/humanoid.equipment/`): its download index, an entry's files, an item's
 * `humanoid-item` frames, its glTF with the `grip` frame it is held by, and its measured bounds. The art figures hang
 * these on their sockets ([quaternius-units.ts](quaternius-units.ts)) and the fresh fighters' drawer places them on
 * the zone's weapon lines ([fresh-fighters.ts](../fresh-fighters.ts), #1910); neither reads the release another way.
 */
export const EQUIPMENT = "humanoid.equipment";

export type DownloadEntry = { key: string; variant: string; files: string[]; clips?: string };

/** The entry `key`/`variant` of a release's rolling download index (`asset-downloads-v1`). */
export function bundleEntry(index: unknown, key: string, variant = "default"): DownloadEntry {
  const value = index as { schema?: unknown; entries?: DownloadEntry[] } | null;
  const entry = value?.schema === "asset-downloads-v1" && Array.isArray(value.entries)
    ? value.entries.find((entry) => entry.key === key && entry.variant === variant) : undefined;
  if (!entry) { throw new Error(`The Ranger download index has no ${key}/${variant} entry.`); }
  return entry;
}

/** The one file of `entry` that ends with `suffix`. */
export function entryFile(entry: DownloadEntry, suffix: string): string {
  const files = entry.files.filter((file) => file.endsWith(suffix));
  if (files.length !== 1) { throw new Error(`The Ranger entry ${entry.key} must declare one ${suffix} file.`); }
  return files[0]!;
}

/** The URL of `path` in the fetched release `release` under `characters/`. */
export function releaseUrl(path: string, release: string): string {
  return new URL(path, new URL(`${import.meta.env.BASE_URL}characters/${release}/`, window.location.href)).href;
}

/** The JSON file `path` of the fetched release `release`. */
export async function releaseJson(path: string, release: string): Promise<unknown> {
  const response = await fetch(releaseUrl(path, release));
  if (!response.ok) {
    throw Object.assign(new Error(`Ranger bundle file ${path} is missing (${response.status}); run scripts/fetch-bundles.sh.`), { response });
  }
  return response.json();
}

let index: Promise<unknown> | null = null;

/**
 * The equipment release's download index, fetched once a page and tried again ({@link retrying}): no figure loads
 * without it. After the last try failed, the next ask starts over.
 */
export function equipmentIndex(): Promise<unknown> {
  index ??= retrying(() => releaseJson(`${EQUIPMENT.replaceAll(".", "-")}.index.json`, EQUIPMENT)).catch((error: unknown) => {
    index = null;
    throw error;
  });
  return index;
}

/** The glTF URL of the equipment item `key` in `index` ({@link equipmentIndex}). */
export function equipmentUrl(index: unknown, key: string, variant?: string): string {
  return releaseUrl(entryFile(bundleEntry(index, key, variant), ".gltf"), EQUIPMENT);
}

/**
 * Where the frame `name` of equipment item `key` lies in its grip frame (its `humanoid-item` descriptor, metres):
 * `grip.offhand` is where the off hand holds a two-handed item (#1718), `strike.tip` the end it strikes with. Null for
 * an item without that frame.
 */
export async function itemFrame(index: unknown, key: string, name: string): Promise<readonly [number, number, number] | null> {
  return descriptorFrame(await releaseJson(entryFile(bundleEntry(index, key), ".humanoid-item.json"), EQUIPMENT), name);
}

/** Where the frame `name` lies in a `humanoid-item` `descriptor`'s grip frame; null without that frame. */
export function descriptorFrame(descriptor: unknown, name: string): readonly [number, number, number] | null {
  const item = descriptor as { frames?: { name?: unknown; translation?: unknown }[] } | null;
  const frame = item?.frames?.find((each) => each.name === name);
  const [x, y, z] = Array.isArray(frame?.translation) ? frame.translation as unknown[] : [];
  return typeof x === "number" && typeof y === "number" && typeof z === "number" ? [x, y, z] : null;
}

/** A loaded scene and the inverse of its `grip` frame; null for a scene without one (a hairstyle, authored in rest model space). */
export type Gripped = { scene: THREE.Object3D; gripInverse: THREE.Matrix4 | null };

/** `scene` with its world matrices current, and the inverse of its `grip` frame: an item is held by its grip, holder = socket × grip⁻¹. */
export function gripped(scene: THREE.Object3D): Gripped {
  scene.updateMatrixWorld(true);
  const grip = scene.getObjectByName("grip");
  return { scene, gripInverse: grip ? grip.matrixWorld.clone().invert() : null };
}

/** The glTF scene at `url`, {@link gripped}; `prepare` adjusts the scene before its matrices are taken. */
export async function loadGripped(loader: GltfSource, url: string, prepare?: (scene: THREE.Object3D) => void): Promise<Gripped> {
  const scene = (await loader.loadAsync(url)).scene;
  prepare?.(scene);
  return gripped(scene);
}

/**
 * Each `humanoid-equipment` item's measured bounds in its holder's frame, without its scale (#1839), by key: taken from
 * the first copy hung on a figure or placed on a fresh fighter, before a unit's merge folds its meshes into the
 * figure's skin. Stick figures draw them where a figure carries the item, and the fresh fighters' drawer fits an item
 * to its weapon line by them.
 */
export const itemBounds = new Map<string, THREE.Box3>();
/** Items measured since the last {@link takeItemsMeasured}: the `stick-figure-frame` work counter. */
let itemsMeasured = 0;
const boundsInverse = new THREE.Matrix4();
const boundsMatrix = new THREE.Matrix4();
const boundsPart = new THREE.Box3();
const boundsPoint = new THREE.Vector3();

/**
 * Measures item `key`'s bounds in `holder`'s frame the first time a copy with meshes is hung. A skinned item (a bow on
 * its rig) is measured as its joints pose it: its stored positions are in the skin's own space, not metres.
 */
export function measureItem(key: string, holder: THREE.Object3D): void {
  if (itemBounds.has(key)) { return; }
  // The chain below the holder is what matters: its own (stale) world matrix cancels out.
  holder.updateWorldMatrix(false, true);
  boundsInverse.copy(holder.matrixWorld).invert();
  const box = new THREE.Box3();
  holder.traverse((object) => {
    if (!(object instanceof THREE.Mesh) || !object.geometry.getAttribute("position")) { return; }
    const geometry = object.geometry as THREE.BufferGeometry;
    if (object instanceof THREE.SkinnedMesh) {
      // A posed vertex comes back in the skin's bind frame; the bind matrix takes it to the world the joints are in.
      boundsMatrix.copy(object.bindMatrixInverse).invert().premultiply(boundsInverse);
      const count = geometry.getAttribute("position").count;
      for (let vertex = 0; vertex < count; vertex += 1) {
        box.expandByPoint(object.getVertexPosition(vertex, boundsPoint).applyMatrix4(boundsMatrix));
      }
      return;
    }
    if (!geometry.boundingBox) { geometry.computeBoundingBox(); }
    box.union(boundsPart.copy(geometry.boundingBox!).applyMatrix4(boundsMatrix.multiplyMatrices(boundsInverse, object.matrixWorld)));
  });
  if (box.isEmpty()) { return; }
  itemBounds.set(key, box);
  itemsMeasured += 1;
}

/** Item bounds measured since the last call (#1839): each key once, never again on later frames or figures. */
export function takeItemsMeasured(): number {
  const measured = itemsMeasured;
  itemsMeasured = 0;
  return measured;
}

/**
 * One equipment item as the fresh fighters' drawer places it (#1910): its scene to copy, the inverse of its grip
 * frame, its bounds in the grip frame, and how far along the grip's +Y it strikes: its `strike.tip` frame where its
 * descriptor has one, else its measured extent.
 */
export type EquipmentModel = {
  scene: THREE.Object3D;
  gripInverse: THREE.Matrix4;
  bounds: THREE.Box3;
  /** Metres from the grip to the tip along +Y. */
  reach: number;
  /** Drawn through a rig (a bow): a copy needs its own joints. */
  skinned: boolean;
};

/** Loads equipment item `key` for the drawer; rejects for an item the release lacks or that cannot be held. */
export type EquipmentSource = (key: string) => Promise<EquipmentModel>;

/** An {@link EquipmentSource} over `loader`: each item's default variant, loaded and measured once. */
export function equipmentSource(loader: GLTFLoader): EquipmentSource {
  const models = new Map<string, Promise<EquipmentModel>>();
  const load = async (key: string): Promise<EquipmentModel> => {
    const index = await equipmentIndex();
    const [{ scene, gripInverse }, tip] = await Promise.all([
      loadGripped(loader, equipmentUrl(index, key)),
      itemFrame(index, key, "strike.tip").catch(() => null),
    ]);
    if (!gripInverse) { throw new Error(`The equipment item ${key} has no grip frame.`); }
    return equipmentModel(key, scene, gripInverse, tip?.[1] ?? null);
  };
  return (key) => {
    let model = models.get(key);
    if (!model) { models.set(key, model = load(key)); }
    return model;
  };
}

/** `scene` as the {@link EquipmentModel} of item `key`, held by `gripInverse`; `tip` is its `strike.tip` along +Y, if any. */
export function equipmentModel(key: string, scene: THREE.Object3D, gripInverse: THREE.Matrix4, tip: number | null): EquipmentModel {
  measureItem(key, scene);
  const measured = itemBounds.get(key);
  if (!measured) { throw new Error(`The equipment item ${key} has no geometry.`); }
  const bounds = measured.clone().applyMatrix4(gripInverse);
  const reach = tip !== null && tip > 0 ? tip : bounds.max.y;
  if (!(reach > 0)) { throw new Error(`The equipment item ${key} does not reach along its grip's +Y.`); }
  let skinned = false;
  scene.traverse((object) => { skinned ||= object instanceof THREE.SkinnedMesh; });
  return { scene, gripInverse, bounds, reach, skinned };
}
