import * as THREE from "three";
import type { GLTF } from "three/examples/jsm/loaders/GLTFLoader.js";
import { bundleUrl, presentationAssets } from "./presentation-assets";
import { loadBundleGltfs } from "./static-bundle";
import type { PresentedEffect } from "./unit-presenter";


/** One pooled copy of an entry: its own materials and clip action. */
type Instance = {
  root: THREE.Object3D;
  mixer: THREE.AnimationMixer;
  actions: Map<string, THREE.AnimationAction>;
};

/**
 * The spell effects' modelled pieces (#894): asset-tooling's arrows, bolts and knives in the air and the vines and ice
 * that hold a unit, drawn where the shared Rust presenter places them, as the native client does. Each entry loads once;
 * its instances are pooled copies with their own materials and mixer, reused frame to frame and hidden while unused.
 */
export class KitEffects {
  readonly root = new THREE.Group();
  #entries = new Map<string, GLTF>();
  #pools = new Map<string, Instance[]>();
  #loading: Promise<boolean> | null = null;
  #loaded = false;
  #shown = 0;

  constructor() {
    this.root.name = "kit-effects";
  }

  /** Whether the bundle loaded: the presenter then hands its pieces over. */
  get loaded(): boolean {
    return this.#loaded;
  }

  /** Loads the bundle once; settles drawable (true) or failed (false), never fatal to the world. */
  load(): Promise<boolean> {
    this.#loading ??= this.#load().then(() => {
      this.#loaded = true;
      return true;
    }, (error: unknown) => {
      console.error(`The spell effect bundle did not load: ${error instanceof Error ? error.message : String(error)}`);
      return false;
    });
    return this.#loading;
  }

  async #load(): Promise<void> {
    // The `spell-effects` kit (#894).
    const { spellEffectsBundle, spellEffectKeys } = presentationAssets();
    const bundle = bundleUrl(spellEffectsBundle);
    (await loadBundleGltfs(bundle, spellEffectKeys)).forEach((gltf, index) => this.#entries.set(spellEffectKeys[index]!, gltf));
  }

  #instance(key: string): Instance | null {
    const gltf = this.#entries.get(key);
    if (!gltf) { return null; }
    const root = gltf.scene.clone(true);
    root.matrixAutoUpdate = false;
    root.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) { return; }
      // Effects glow and fade rather than take the world's light (lighting.ts): an unlit copy shows the authored
      // colour, its emissive where it glows, times COLOR_0's colour and alpha.
      const own = (source: THREE.Material) => {
        const standard = source instanceof THREE.MeshStandardMaterial ? source : null;
        const glows = standard !== null && standard.emissive.getHex() !== 0;
        const color = (glows ? standard.emissive : standard?.color ?? new THREE.Color(1, 1, 1)).clone();
        return new THREE.MeshBasicMaterial({
          color, vertexColors: object.geometry.hasAttribute("color"), transparent: source.transparent,
          opacity: source.opacity, side: source.side, depthWrite: !source.transparent,
        });
      };
      object.material = Array.isArray(object.material) ? object.material.map(own) : own(object.material);
      object.frustumCulled = false;
    });
    const mixer = new THREE.AnimationMixer(root);
    const actions = new Map(gltf.animations.map((clip) => [clip.name, mixer.clipAction(clip)]));
    this.root.add(root);
    return { root, mixer, actions };
  }

  /** Poses this frame's effects; pooled copies left over are hidden. */
  update(effects: readonly PresentedEffect[]): void {
    if (!this.#loaded) { return; }
    const used = new Map<string, number>();
    for (const effect of effects) {
      const index = used.get(effect.key) ?? 0;
      used.set(effect.key, index + 1);
      const pool = this.#pools.get(effect.key) ?? [];
      this.#pools.set(effect.key, pool);
      const instance = pool[index] ?? this.#instance(effect.key);
      if (!instance) { continue; }
      pool[index] = instance;
      instance.root.visible = true;
      instance.root.matrix.fromArray(effect.model);
      instance.root.matrixWorldNeedsUpdate = true;
      const action = effect.clip ? instance.actions.get(effect.clip) : undefined;
      if (action) {
        if (!action.isRunning()) { instance.mixer.stopAllAction(); action.play(); }
        const duration = action.getClip().duration;
        action.time = duration > 0 ? effect.time % duration : 0;
        instance.mixer.update(0);
      }
    }
    for (const [key, pool] of this.#pools) {
      pool.slice(used.get(key) ?? 0).forEach((instance) => { instance.root.visible = false; });
    }
    this.#shown = effects.length;
  }

  /** Acceptance state: whether the bundles loaded, their entries and how many effects the last frame showed. */
  observe(): { loaded: boolean; entries: string[]; shown: number } {
    return { loaded: this.#loaded, entries: [...this.#entries.keys()], shown: this.#shown };
  }
}
