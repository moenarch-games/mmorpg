import * as THREE from "three";
import { InstancedLevels } from "./instanced-levels";
import { generateMissingTangents, loadBundleGltfs, shareMaterials } from "./static-bundle";
import { retainedBundle } from "./zone-lifecycle";

/** A moving piece of the `greyhaven-workings` kit this frame: its place in the presenter's key list, its model and how much of it shows. */
export type PresentedPiece = { entry: number; fade: number; model: Float32Array };

/** Where `scripts/fetch-kits.sh` puts the kit; its still pieces are an ordinary placed kit (`placed-kit.ts`). */
const BUNDLE = `${import.meta.env.BASE_URL}kits/greyhaven-workings.kit/`;
/** Most pieces of one entry drawn at once. A piece beyond it is left out: debris (16 in view) and boards stay well below. */
const MOST = 32;
/** How many of the kit's files load at once. */
const CONCURRENCY = 6;

/**
 * The moving pieces of the `greyhaven-workings` kit, drawn where the shared Rust presenter places them
 * (`mmorpg_presentation::units::workings`), as the native client does: traps, crates and barrels and what they break
 * into, practice targets, the merchant's handcart, Ice Walls and Earth Pillars, what is thrown or set down. Each entry
 * is one instanced mesh per primitive. Until the bundle loads, or if it fails, the presenter draws plain boxes.
 */
export class KitPieces {
  readonly root = new THREE.Group();
  #levels: InstancedLevels | null = null;
  #loading: Promise<boolean> | null = null;
  #settled = false;
  #used: Uint8Array = new Uint8Array(0);
  #shown = new Float32Array(0);
  #drawn = 0;

  constructor() {
    this.root.name = "kit-pieces";
  }

  /** Whether the bundle loaded: the presenter then hands its pieces over. */
  get loaded(): boolean {
    return this.#levels !== null;
  }

  /** Whether `load` settled, drawable or failed. */
  get settled(): boolean {
    return this.#settled;
  }

  /** Loads the entries `keys` once, in the presenter's order; settles drawable (true) or failed (false), never fatal to the world. */
  load(keys: () => readonly string[]): Promise<boolean> {
    this.#loading ??= this.#load(keys()).then(() => true, (error: unknown) => {
      console.error(`The greyhaven-workings bundle's moving pieces did not load: ${error instanceof Error ? error.message : String(error)}`);
      return false;
    }).finally(() => { this.#settled = true; });
    return this.#loading;
  }

  async #load(keys: readonly string[]): Promise<void> {
    const scenes = await retainedBundle(`kit-pieces:${BUNDLE}`, async () => {
      const gltfs = await loadBundleGltfs(BUNDLE, keys, CONCURRENCY);
      shareMaterials(gltfs);
      await generateMissingTangents(gltfs).catch(() => undefined);
      return gltfs.map((gltf) => gltf.scene);
    });
    const at = new THREE.Matrix4().elements;
    const places = keys.flatMap((key) => Array.from({ length: MOST }, () => ({ key, matrix: at })));
    this.#levels = await InstancedLevels.inPieces("greyhaven-workings.pieces", keys, scenes.map((scene) => [scene]), places);
    this.#used = new Uint8Array(keys.length);
    this.#shown = new Float32Array(places.length * 3);
    this.root.add(this.#levels.root);
  }

  /** Places this frame's pieces. */
  update(pieces: readonly PresentedPiece[]): void {
    const levels = this.#levels;
    if (!levels) { return; }
    if (pieces.length === 0 && this.#drawn === 0) { levels.settle(); return; }
    this.#used.fill(0);
    let count = 0;
    for (const piece of pieces) {
      const slot = this.#used[piece.entry];
      if (slot === undefined || slot >= MOST) { continue; }
      this.#used[piece.entry] = slot + 1;
      const placement = piece.entry * MOST + slot;
      levels.move(placement, piece.model);
      this.#shown[count * 3] = placement;
      this.#shown[count * 3 + 1] = 0;
      this.#shown[count * 3 + 2] = piece.fade;
      count += 1;
    }
    levels.apply(this.#shown.subarray(0, count * 3));
    this.#drawn = count;
  }

  /** Acceptance state: whether the bundle loaded and how many pieces the last frame placed. */
  observe(): { loaded: boolean; shown: number } {
    return { loaded: this.loaded, shown: this.#drawn };
  }
}
