import * as THREE from "three";
import { InstancedLevels } from "./instanced-levels";
import type { DrawnKits } from "./scenery-nodes";
import { applyLayeredSurface, layeredSurfaceMaterial, type LayeredSurface } from "./layered-surface";
import { bundleUrl, presentationAssets } from "./presentation-assets";
import { drawnResources, generateMissingTangents, loadBundleGltfs, shareMaterials } from "./static-bundle";
import { applySurfaceDetail, type KitSurfaceDetail } from "./surface-detail";
import { freeHandle, retainedBundle } from "./zone-lifecycle";

/** A bundle the shared Rust presentation places at fixed placements. */
export type PlacedKitName = "nature" | "climbing" | "crag" | "gather";

/** A placed kit's bundle: its URL, its descriptor attachment and its name in messages. */
export type KitBundle = { bundle: string; descriptor: string; label: string };

/**
 * The bundle of an ordinary placed kit of the shared inventory (#683, `mmorpg-wasm`'s `placedKits`), whose `bundle` is
 * its directory under the site root. Registering a kit there is all an ordinary kit needs: the world view draws every
 * one alike.
 */
function inventoryKitBundle(kit: KitBundle): KitBundle {
  return { bundle: `${import.meta.env.BASE_URL}${kit.bundle}/`, descriptor: kit.descriptor, label: kit.label };
}

/** Where `scripts/fetch-bundles.sh` puts each named kit's bundle in `web/public`, and its descriptor attachment. */
const KITS: Record<PlacedKitName, KitBundle> = {
  /** The pinned `greyhaven-nature` bundle: Greyhaven's trees, rocks and bushes (#49). */
  nature: { bundle: `${import.meta.env.BASE_URL}scenery/greyhaven.nature/`, descriptor: "nature-descriptor", label: "greyhaven.nature" },
  /** The rolling `climbing-kit` bundle: Greyhaven's ladders, ropes and ivy (#621). */
  climbing: { bundle: `${import.meta.env.BASE_URL}scenery/climbing.kit/`, descriptor: "climbing-descriptor", label: "climbing.kit" },
  /** The rolling `crag-kit` bundle: the rock modules over Greyhaven's highland crags (#668), KTX2 textures. */
  get crag(): KitBundle {
    const bundle = presentationAssets().cragKitBundle;
    return { bundle: bundleUrl(bundle), descriptor: "crag-descriptor", label: bundle.slice(bundle.lastIndexOf("/") + 1) };
  },
  /** The rolling `gatherables` bundle: the basin's ore veins, full and spent (#917, asset-tooling#763). */
  gather: { bundle: `${import.meta.env.BASE_URL}scenery/gatherables.kit/`, descriptor: "gatherables-descriptor", label: "gatherables.kit" },
};

/** The shared level-of-detail selection (`mmorpg_presentation::lod::Lods`, through `mmorpg-wasm`'s `KitLods`). */
export type KitLodsHandle = {
  /** An entry's variants, finest first, as `entry/variant`. */
  variants(entry: string): string[];
  /**
   * Per drawn level its placement, level and fade (1 settled; `t` incoming, `-t` outgoing), three floats each, or
   * `undefined` when unchanged since the previous update (the camera rests and nothing fades).
   */
  update(x: number, y: number, z: number, fovY: number, clipFromWorld: Float32Array, seconds: number, bias: number, fade: boolean): Float32Array | undefined;
  /** Hides placement `index`, or shows it again (#917: a vein's full or spent look). */
  setHidden?(index: number, hidden: boolean): void;
  /**
   * The direction sunlight travels while the sun casts shadows, or empty (#1038): placements outside the view whose
   * shadow may fall inside stay drawn, so the sun cascades can cast them.
   */
  setSun?(direction: Float64Array): void;
};

export type PlacedKitSource = {
  /** A named kit ([`PlacedKitName`]) or an ordinary inventory kit's name. */
  kit: string;
  /** An ordinary inventory kit's bundle, its directory under the site root ([`inventoryKitBundle`]); a named kit's comes from its name. */
  bundle?: KitBundle;
  /** The static-scene stand-in an inventory kit hides once drawn (#1011), if it has one. */
  standIn?: keyof DrawnKits;
  entries: readonly string[];
  /** Every placement: its entry and 16 column-major model floats (metres) and its base-colour multiplier (#1675). */
  placements: readonly { key: string; matrix: Float32Array; tint?: number }[];
  /** The shared selection for these placements from the bundle's descriptor JSON. */
  lods(descriptor: string): KitLodsHandle;
  /** The layered surface the descriptor JSON declares (#732), or null for a baked kit. */
  surface?(descriptor: string): LayeredSurface | null;
  /** The surface detail the descriptor JSON declares (#1745), or null without a `surfaceDetail` block. */
  surfaceDetail?(descriptor: string): KitSurfaceDetail | null;
};

/** The descriptor JSON of `kit`, from its manifest's attachment. */
async function kitDescriptor(kit: KitBundle): Promise<string> {
  const base = new URL(kit.bundle, window.location.href);
  const response = await fetch(new URL("manifest.json", base));
  if (!response.ok) { throw new Error(`manifest ${response.status}`); }
  const manifest = await response.json() as { assets?: { attachments?: { name: string; path: string }[] }[] };
  const attachment = manifest.assets?.flatMap((asset) => asset.attachments ?? []).find((entry) => entry.name === kit.descriptor);
  if (!attachment) { throw new Error(`the bundle has no ${kit.descriptor}`); }
  const descriptor = await fetch(new URL(attachment.path, base));
  if (!descriptor.ok) { throw new Error(`${kit.descriptor} ${descriptor.status}`); }
  return descriptor.text();
}

/**
 * The scenes of `keys` in `kit`'s bundle, prepared once for every zone (#1005): one texture per image and one material
 * per name across every entry and level (#53), a layered kit's surface (#732), a kit's surface detail (#1745) and the
 * tangents normal maps need.
 */
async function preparedKitScenes(kit: KitBundle, keys: readonly string[], surface: LayeredSurface | null, detail: KitSurfaceDetail | null): Promise<THREE.Object3D[]> {
  // A layered kit (#732) loads its shared surface library too, last.
  const gltfs = await loadBundleGltfs(kit.bundle, surface ? [...keys, surface.library] : keys);
  const library = surface ? gltfs.pop()!.scene : null;
  shareMaterials(gltfs);
  if (surface && library) {
    applyLayeredSurface(gltfs.map((gltf) => gltf.scene), surface, layeredSurfaceMaterial(surface, library));
  }
  if (detail) {
    await applySurfaceDetail(gltfs.map((gltf) => gltf.scene), keys, detail);
  }
  // Without tangents the normal maps are not applied, but the bundle's art still draws.
  await generateMissingTangents(gltfs).catch((error: unknown) => {
    console.warn(`${kit.label}: drawing without generated tangents: ${error instanceof Error ? error.message : String(error)}`);
  });
  return gltfs.map((gltf) => gltf.scene);
}

/**
 * An asset-tooling bundle drawn at the placements the shared Rust presentation gives, as the native client does:
 * Greyhaven's trees, rocks and bushes from `greyhaven-nature` (#49) and its ladders, ropes and ivy from the
 * `climbing-kit` (#621). Each entry level is one instanced mesh per primitive whose geometry and materials every
 * placement shares ([`InstancedLevels`]); the shared selection picks each placement's level per frame and cross-fades
 * switches. Until the bundle loads (or when it fails) none is drawn and the static scene keeps the kit's procedural
 * fallback. Presentation only.
 */
export class PlacedKit {
  readonly #source: PlacedKitSource;
  #levels: InstancedLevels | null = null;
  #lods: KitLodsHandle | null = null;
  #descriptor: string | null = null;
  #loading: Promise<boolean> | null = null;
  #changed = false;
  #rootsRevision = 0;
  #disposed = false;
  /** Placements switched off (#917), applied once the selection exists. */
  readonly #hidden = new Map<number, boolean>();
  readonly #clip = new THREE.Matrix4();
  readonly #clipFloats = new Float32Array(16);
  readonly #sun = new Float64Array(3);
  static readonly #noSun = new Float64Array(0);

  constructor(source: PlacedKitSource) {
    this.#source = source;
  }

  get #bundle(): KitBundle {
    return this.#source.bundle ? inventoryKitBundle(this.#source.bundle) : KITS[this.#source.kit as PlacedKitName];
  }

  /** Loads the bundle once; settles drawable (true) or failed (false), never fatal to the world. */
  load(): Promise<boolean> {
    if (this.#disposed) { return Promise.resolve(false); }
    this.#loading ??= this.#load().then(() => true, (error: unknown) => {
      console.error(`The ${this.#bundle.label} bundle did not load: ${error instanceof Error ? error.message : String(error)}`);
      return false;
    });
    return this.#loading;
  }

  async #load(): Promise<void> {
    const placements = this.#source.placements;
    if (placements.length === 0) { return; }
    const kit = this.#bundle;
    // The descriptor and the prepared scenes are the bundle's, retained for every zone that draws it (#1005).
    const text = await retainedBundle(`placed-kit:descriptor:${kit.bundle}:${kit.descriptor}`, () => kitDescriptor(kit));
    if (this.#disposed) { return; }
    const lods = this.#source.lods(text);
    try {
      const entries = this.#source.entries;
      const variants = entries.map((entry) => lods.variants(entry));
      const keys = variants.flat();
      const scenes = await retainedBundle(`placed-kit:scenes:${kit.bundle}:${keys.join(",")}`,
        () => preparedKitScenes(kit, keys, this.#source.surface?.(text) ?? null, this.#source.surfaceDetail?.(text) ?? null));
      // A zone replaced while the bundle loaded keeps nothing (#1005).
      if (this.#disposed) { freeHandle(lods); return; }
      let next = 0;
      const levels = variants.map((entryLevels) => entryLevels.map(() => scenes[next++]!));
      this.#levels = new InstancedLevels(kit.label, entries, levels, placements);
    } catch (error) {
      freeHandle(lods);
      throw error;
    }
    this.#descriptor = text;
    this.#lods = lods;
    for (const [index, hidden] of this.#hidden) { lods.setHidden?.(index, hidden); }
    this.#changed = true;
    this.#rootsRevision += 1;
  }

  /**
   * Releases what this kit owns for its zone (#1005): the instanced levels and the shared selection's WASM handle. The
   * retained bundle scenes stay for a revisit; a load still in flight attaches nothing. Later calls do nothing.
   */
  dispose(): void {
    if (this.#disposed) { return; }
    this.#disposed = true;
    this.#levels?.dispose();
    this.#levels = null;
    freeHandle(this.#lods);
    this.#lods = null;
    this.#changed = true;
    this.#rootsRevision += 1;
  }

  /** Hides placement `index` (in the source's placement order), or shows it again (#917). */
  setHidden(index: number, hidden: boolean): void {
    if (this.#hidden.get(index) === hidden) { return; }
    this.#hidden.set(index, hidden);
    this.#lods?.setHidden?.(index, hidden);
  }

  /** The bundle's descriptor JSON once the kit is drawn. */
  get descriptor(): string | null {
    return this.#lods ? this.#descriptor : null;
  }

  /** Whether the kit is drawn (loaded); the static scene hides its fallback then. */
  get drawn(): boolean {
    return this.#lods !== null;
  }

  /**
   * Picks each placement's level for `camera` and places the instances; `fade` false switches at once. With `sun`, the
   * direction sunlight travels while it casts shadows, a placement outside the view whose shadow may fall inside stays
   * drawn (#1038): the selection is the sun cascades' caster set too, and they cull it per cascade.
   */
  update(camera: THREE.PerspectiveCamera, seconds: number, fade: boolean, sun: readonly number[] | null = null, bias = 1): void {
    const lods = this.#lods;
    if (!lods || !this.#levels) { return; }
    if (sun) { this.#sun.set(sun); }
    lods.setSun?.(sun ? this.#sun : PlacedKit.#noSun);
    this.#clip.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse);
    this.#clipFloats.set(this.#clip.elements);
    const p = camera.position;
    // Unchanged (camera at rest, nothing fading): the instances stay uploaded as they are.
    const shown = lods.update(p.x, p.y, p.z, THREE.MathUtils.degToRad(camera.fov), this.#clipFloats, seconds, bias, fade);
    if (shown) { this.#levels.apply(shown); } else { this.#levels.settle(); }
  }

  /** The drawn root, and whether it changed since the last call. */
  roots(): { roots: THREE.Object3D[]; changed: boolean } {
    const changed = this.#changed;
    this.#changed = false;
    return { roots: this.drawn && this.#levels ? [this.#levels.root] : [], changed };
  }

  /** Moves whenever the drawn roots may change (the world frame's root registry, #1060). */
  get rootsRevision(): number { return this.#rootsRevision; }

  /** Appends the drawn roots without consuming `roots()`'s change flag. */
  collectRoots(into: THREE.Object3D[]): void {
    if (this.drawn && this.#levels) { into.push(this.#levels.root); }
  }

  /**
   * Acceptance state: whether the bundle is drawn, how many placements and how many instances each entry level draws,
   * and the distinct materials and textures it uses (each material counts its cross-fade copy too).
   */
  observe(): { loaded: boolean; placements: number; drawn: Record<string, number[]>; materials: number; textures: number } {
    const drawn: Record<string, number[]> = {};
    const counts = this.#levels?.counts ?? [];
    this.#source.entries.forEach((entry, index) => { drawn[entry] = [...(counts[index] ?? [])]; });
    const { materials, textures } = drawnResources(this.#levels?.root);
    return { loaded: this.drawn, placements: this.#source.placements.length, drawn, materials: materials.size, textures: textures.size };
  }
}
