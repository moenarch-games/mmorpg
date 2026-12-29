import type * as THREE from "three";
import type { GLTF } from "three/examples/jsm/loaders/GLTFLoader.js";
import { loadBundleGltfs } from "./static-bundle";
import type { LivestockSource } from "./scenery";
import { retainedBundle } from "./zone-lifecycle";
import { cloneAnimal, poseAnimal, releaseAnimal, type ClipAnimal } from "./ambient-animals";

/** The rolling `greyhaven-farm-animals` bundle (#849) the ambient farm animals come from. */
const FARM_BUNDLE = `${import.meta.env.BASE_URL}scenery/greyhaven.farm-animals/`;
/** Floats per animal in a livestock frame: 16 model floats, the clip index and the clip time. */
const STRIDE = 18;

/**
 * The zone's simulated livestock (#1019): Lise's stray ewe and the ewes of her fold are NPCs the zone moves and wounds,
 * and the shared presenter poses each one in view as a farm sheep (`livestockFrame`): walking while it moves, grazing
 * while it stands, lying on its side once it fell. Drawn like the ambient animals (#849) with skinned clones of the
 * farm bundle's sheep, one per projected animal, grown as more come into view. The bundle loads the first time any
 * livestock is projected; until then, or if it fails, they are simply absent.
 */
export class Livestock {
  readonly #source: LivestockSource;
  #gltf: GLTF | null = null;
  #loading: Promise<boolean> | null = null;
  #sheep: ClipAnimal[] = [];
  #rootsRevision = 0;
  #disposed = false;

  constructor(source: LivestockSource) {
    this.#source = source;
  }

  /** Loads the sheep once; settles drawable (true) or failed (false), never fatal to the world. */
  load(): Promise<boolean> {
    if (this.#disposed || this.#source.species === "") { return Promise.resolve(false); }
    this.#loading ??= retainedBundle(`livestock:${FARM_BUNDLE}:${this.#source.species}`, () => loadBundleGltfs(FARM_BUNDLE, [this.#source.species]))
      .then((gltfs) => {
        if (!this.#disposed) { this.#gltf = gltfs[0] ?? null; }
        return this.#gltf !== null;
      }, (error: unknown) => {
        console.error(`The livestock bundle did not load: ${error instanceof Error ? error.message : String(error)}`);
        return false;
      });
    return this.#loading;
  }

  /** Releases the clones' mixers and skeletons (#1005); the retained species scene stays. Later calls do nothing. */
  dispose(): void {
    if (this.#disposed) { return; }
    this.#disposed = true;
    this.#sheep.forEach(releaseAnimal);
    this.#sheep = [];
    this.#rootsRevision += 1;
  }

  /** Poses one sheep per animal of `frame` (the presenter's `livestockFrame`) and hides the rest. */
  update(frame: Float32Array): void {
    const count = Math.floor(frame.length / STRIDE);
    if (count > 0 && this.#gltf === null) { void this.load(); }
    const gltf = this.#gltf;
    if (gltf === null || this.#disposed) { return; }
    while (this.#sheep.length < count) {
      this.#sheep.push(cloneAnimal(gltf, this.#source.species, this.#source.clips));
      this.#rootsRevision += 1;
    }
    for (let index = 0; index < this.#sheep.length; index += 1) {
      const sheep = this.#sheep[index]!;
      sheep.root.visible = index < count;
      if (index >= count) { continue; }
      const at = index * STRIDE;
      sheep.root.matrix.fromArray(frame, at);
      sheep.root.matrixWorldNeedsUpdate = true;
      poseAnimal(sheep, frame[at + 16]!, frame[at + 17]!);
    }
  }

  /** Moves whenever the drawn roots may change (the world frame's root registry, #1060). */
  get rootsRevision(): number { return this.#rootsRevision; }

  /** Appends the drawn roots. */
  collectRoots(into: THREE.Object3D[]): void {
    for (const sheep of this.#sheep) { into.push(sheep.root); }
  }
}
