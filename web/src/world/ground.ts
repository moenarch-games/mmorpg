import * as THREE from "three";
import { LitMaterial, type Sampling, type Vec3 } from "@moritzbrantner/three-lighting";
import { linear, lookMaterials } from "./lighting";
import type { TerrainStreamSource } from "./scenery-nodes";
import { bundleUrl, presentationAssets } from "./presentation-assets";
import { loadBundleGltfs, readBundleAttachment } from "./static-bundle";
import { GrowingBatch, type GrowingPlaced } from "./static-batches";
import { freeHandle, retainedBundle } from "./zone-lifecycle";

/** `mmorpg_presentation::ground::MASK_CUTOFF`: an overlay texel shows where weight × height alpha reaches it. */
const MASK_CUTOFF = 0.5;
/**
 * `mmorpg_presentation::ground::OVERLAY_ALPHA`: an overlay material's alpha, below the cut-off, so its shadow (cut by
 * the material's alpha alone) is cut away; its vertex alpha is its weight over this.
 */
const OVERLAY_ALPHA = 0.25;
/**
 * The flat surface of far tiles and layers without textures: as matte as the textured ground (#870). The glossier
 * `standard_material` surface lit the distant meadows and hillsides facing the sun a pale beige beside the near turf.
 */
const ROUGHNESS = 1;
const METALLIC = 0;
/** `mmorpg_presentation::ground::Layer`, in order. */
const LAYERS = ["grass", "forest", "gravel", "mud", "sand", "path", "rock"] as const;

/** A layer's `sampling` in the bundle's `terrain-descriptor` (asset-tooling#951, `docs/material-sampling.md`). */
type KitSampling = {
  stochastic?: string; rotation?: "free" | "flip" | "none"; weight?: string;
  latticeScaleRepeats?: number; macroMetres?: number; macroStrength?: number;
};
type Descriptor = { layers?: { layer?: string; meanColor?: [number, number, number]; sampling?: KitSampling }[] };

/**
 * The layer's non-repetitive sampling (#1676) as its kit declares it, as `mmorpg-client`'s `ground::sampling` maps it:
 * hex tiling and macro variation (render-engine#263) over the mesh's UVs, which `mmorpg_presentation::ground` lays in
 * world metres per layer (the forest floor turned, rock box-projected), so the lattice runs on across tiles; null for a
 * layer that declares none. A `masked` overlay weighs its copies by luminance: under height weights three-lighting
 * reads the texture's alpha as height only, while an overlay's mask is weight × that height alpha.
 */
export function layerSampling(layer: string, kit: KitSampling | undefined, masked: boolean): Sampling | null {
  if (!kit) { return null; }
  const hex = kit.stochastic === "hex"
    ? {
      scale: kit.latticeScaleRepeats ?? 1,
      rotation: kit.rotation ?? "free",
      weight: !masked && kit.weight === "height" ? "heightAlpha" as const : "luminance" as const,
      // One lattice per layer, so overlapping layers do not turn their copies alike.
      seed: LAYERS.indexOf(layer as (typeof LAYERS)[number]) + 1,
    }
    : null;
  const macro = (kit.macroMetres ?? 0) > 0 && (kit.macroStrength ?? 0) > 0
    ? { scaleM: kit.macroMetres!, strength: kit.macroStrength! }
    : null;
  return hex || macro ? { mapping: "uv0", hex, macro } : null;
}

/** One unpacked tile draw (`static_scene::pack` in `mmorpg-wasm`); colours sRGB 0–1. */
export type TileDraw = {
  layer: string; overlay: boolean; far: boolean;
  positions: Float32Array; normals: Float32Array; colors: Float32Array; uvs: Float32Array; tangents: Float32Array;
  alpha: Float32Array; indices: Uint32Array;
};

/** A fixed textured roof; the shared scene owns its rest transform and cutaway part. */
export type CutawaySurface = { part: number; draw: TileDraw; model: Float32Array };

/** Unpacks one tile level's draws; malformed data fails closed. */
export function unpackTile(data: Float32Array): TileDraw[] {
  const draws: TileDraw[] = [];
  let at = 1;
  const take = (count: number) => {
    if (at + count > data.length) { throw new Error("Invalid terrain tile: truncated"); }
    const out = data.subarray(at, at + count);
    at += count;
    return out;
  };
  for (let index = 0; index < data[0]!; index += 1) {
    const [layer, overlay, far, vertices, indices] = take(5);
    const name = LAYERS[layer!];
    if (name === undefined) { throw new Error(`Invalid terrain tile: layer ${layer}`); }
    const n = vertices!;
    draws.push({
      layer: name, overlay: overlay === 1, far: far === 1,
      positions: take(n * 3), normals: take(n * 3), colors: take(n * 3), uvs: take(n * 2), tangents: take(n * 4), alpha: take(n),
      indices: Uint32Array.from(take(indices!)),
    });
  }
  return draws;
}

/** The ground's tint in Greyhaven's look (#1727, `lookMaterials`), on every terrain level as natively. */
function groundTint(): Vec3 {
  return lookMaterials().ground.tint;
}

function flatMaterial(overlay: boolean): LitMaterial {
  return new LitMaterial({
    baseColor: groundTint(),
    perceptualRoughness: ROUGHNESS, metallic: METALLIC, alpha: overlay ? OVERLAY_ALPHA : 1, alphaMode: overlay ? "mask" : "opaque", alphaCutoff: MASK_CUTOFF,
  });
}

/** A tile draw's geometry: textured materials (including coarse rock) carry UVs and tangents. */
function geometry(draw: TileDraw): THREE.BufferGeometry {
  const geometry = new THREE.BufferGeometry();
  const count = draw.positions.length / 3;
  const colors = new Float32Array(count * 4);
  for (let index = 0; index < count; index += 1) {
    colors[index * 4] = linear(draw.colors[index * 3]!);
    colors[index * 4 + 1] = linear(draw.colors[index * 3 + 1]!);
    colors[index * 4 + 2] = linear(draw.colors[index * 3 + 2]!);
    colors[index * 4 + 3] = draw.alpha[index]!;
  }
  geometry.setAttribute("position", new THREE.BufferAttribute(draw.positions, 3));
  geometry.setAttribute("normal", new THREE.BufferAttribute(draw.normals, 3));
  geometry.setAttribute("color", new THREE.BufferAttribute(colors, 4));
  if (!draw.far || draw.layer === "rock") {
    geometry.setAttribute("uv", new THREE.BufferAttribute(draw.uvs, 2));
    geometry.setAttribute("tangent", new THREE.BufferAttribute(draw.tangents, 4));
  }
  geometry.setIndex(new THREE.BufferAttribute(draw.indices, 1));
  return geometry;
}

type Placed = GrowingPlaced;

/**
 * The terrain in visual tiles (#526) with the textured ground layers of #525. Every tile's far level (its relief at
 * eight metres, gentle ground baked into vertex colours and steep rock retaining colour detail without near
 * normal/occlusion maps) is built once; near levels (the opaque grass base and its masked overlays: forest floor,
 * scree, mud, sand, paths, rock) stream around the camera as the shared Rust
 * `TerrainStream` says, a few per frame, and a tile shows its near level only once that is resident. Skirts under every
 * tile edge hide the cracks between levels, as natively. Each near layer's material is its glTF material from
 * asset-tooling's `greyhaven-terrain` bundle, its base colour divided by the texture's mean colour so the vertex
 * colours keep the palette; an overlay's weight is its vertex colour alpha and its mask cuts by weight × the texture's
 * height alpha; its reads are hex-tiled with macro variation as the bundle's descriptor declares (#1676,
 * `layerSampling`). Until the bundle loads (or for a layer it lacks) textured layers draw flat in their vertex colours: the
 * explicit fallback. Presentation only.
 */
export class Ground {
  readonly root = new THREE.Group();
  readonly #stream: TerrainStreamSource;
  readonly #batches = new Map<string, GrowingBatch>();
  readonly #materials = new Map<string, THREE.Material>();
  /** Per tile, its far level; `advance` places them. */
  readonly #far: Placed[][] = [];
  readonly #surfaces: readonly TileDraw[];
  readonly #cutawaySurfaces: readonly CutawaySurface[];
  readonly #near = new Map<number, Placed[]>();
  /** Tiles the stream wants near whose near level is still to be placed, nearest first; each draws its far level until then. */
  #awaiting: number[] = [];
  /** Per tile, whether it last drew its near level. */
  readonly #levels: Uint8Array;
  #cutaways: { part: number; placed: Placed; visible: boolean }[] = [];
  #loading: Promise<boolean> | null = null;
  #disposed = false;
  #textured = new Set<string>();
  /** The layers' textures and the graphics preset's anisotropic filtering of them (#1383). */
  #textures = new Set<THREE.Texture>();
  #anisotropy = 1;

  /** An empty ground; `advance` places what it always holds. */
  constructor(stream: TerrainStreamSource, surfaces: readonly TileDraw[] = [], cutaways: readonly CutawaySurface[] = []) {
    this.#stream = stream;
    this.root.name = presentationAssets().terrainKey;
    this.root.matrixAutoUpdate = false;
    this.#levels = new Uint8Array(stream.count());
    this.#surfaces = surfaces;
    this.#cutawaySurfaces = cutaways;
  }

  /**
   * Places far levels until `budgetMs` has passed, at least one, and with the last of them the textured surfaces and
   * cutaways; true once all stand. All at once took over 150 ms in one task (#1919). Call it until true before the first
   * `update`.
   */
  advance(budgetMs = Number.POSITIVE_INFINITY): boolean {
    const count = this.#levels.length;
    const started = performance.now();
    while (this.#far.length < count) {
      this.#far.push(this.#place(unpackTile(this.#stream.far(this.#far.length)), true));
      if (this.#far.length < count && performance.now() - started >= budgetMs) { return false; }
    }
    this.#place(this.#surfaces, true);
    this.#cutaways = this.#cutawaySurfaces.map((surface) => {
      const mesh = geometry(surface.draw);
      mesh.applyMatrix4(new THREE.Matrix4().fromArray(surface.model));
      return { part: surface.part, placed: this.#batch(surface.draw).add(mesh, true), visible: true };
    });
    return true;
  }

  #batch(draw: TileDraw): GrowingBatch {
    const key = draw.far
      ? draw.layer === "rock" ? "rock-far" : `far-${draw.overlay ? "overlay" : "base"}`
      : `${draw.layer}${draw.overlay ? "-overlay" : ""}`;
    let batch = this.#batches.get(key);
    if (!batch) {
      let material = this.#materials.get(key);
      if (!material) {
        material = flatMaterial(draw.overlay);
        this.#materials.set(key, material);
      }
      // Far levels are placed once; near levels stream (about 15 resident).
      batch = draw.far ? new GrowingBatch(`terrain:${key}`, material, 65_536, 327_680, 512) : new GrowingBatch(`terrain:${key}`, material, 65_536, 196_608, 64);
      this.#batches.set(key, batch);
      this.root.add(batch.mesh);
    }
    return batch;
  }

  #place(draws: readonly TileDraw[], visible: boolean): Placed[] {
    return draws.map((draw) => this.#batch(draw).add(geometry(draw), visible));
  }

  /**
   * Streams near levels for the camera `eye` (metres) and shows each tile at its level. It places near levels until
   * `budgetMs` has passed, at least one, and the rest in the next calls (#1919): the first call's all at once took 100 ms.
   */
  update(eye: readonly [number, number, number], shown: Uint8Array, budgetMs = Number.POSITIVE_INFINITY): void {
    for (const roof of this.#cutaways) {
      const visible = shown[roof.part] !== 0;
      if (visible !== roof.visible) {
        roof.placed.batch.mesh.setVisibleAt(roof.placed.instance, visible);
        roof.visible = visible;
      }
    }
    const update = this.#stream.update(eye[0], eye[1], eye[2]);
    let at = 0;
    const built = update[at++]!;
    for (let index = 0; index < built; index += 1) { this.#awaiting.push(update[at++]!); }
    const evicted = update[at++]!;
    for (let index = 0; index < evicted; index += 1) {
      const tile = update[at++]!;
      this.#awaiting = this.#awaiting.filter((other) => other !== tile);
      for (const placed of this.#near.get(tile) ?? []) { placed.batch.remove(placed); }
      this.#near.delete(tile);
      if (this.#levels[tile] === 1) {
        for (const placed of this.#far[tile]!) { placed.batch.mesh.setVisibleAt(placed.instance, true); }
        this.#levels[tile] = 0;
      }
    }
    const started = performance.now();
    while (this.#awaiting.length > 0) {
      const tile = this.#awaiting.shift()!;
      this.#near.set(tile, this.#place(unpackTile(this.#stream.near(tile)), false));
      // Shown below once its level says near.
      this.#levels[tile] = 0;
      if (performance.now() - started >= budgetMs) { break; }
    }
    for (let tile = 0; tile < this.#levels.length; tile += 1) {
      const near = update[at + tile]! === 1 && this.#near.has(tile) ? 1 : 0;
      if (near === this.#levels[tile]) { continue; }
      for (const placed of this.#far[tile]!) { placed.batch.mesh.setVisibleAt(placed.instance, near === 0); }
      for (const placed of this.#near.get(tile) ?? []) { placed.batch.mesh.setVisibleAt(placed.instance, near === 1); }
      this.#levels[tile] = near;
    }
  }

  /**
   * Loads the near layers' materials once; settles true when every layer is textured, never fatal to the world.
   */
  load(): Promise<boolean> {
    if (this.#disposed) { return Promise.resolve(false); }
    this.#loading ??= this.#load().catch((error: unknown) => {
      console.error(`The Greyhaven terrain bundle did not load: ${error instanceof Error ? error.message : String(error)}`);
      return false;
    });
    return this.#loading;
  }

  async #load(): Promise<boolean> {
    // The descriptor and the layers' glTFs are the bundle's, retained for every zone that draws the terrain (#1005).
    // The `greyhaven-terrain` bundle `scripts/fetch-kits.sh` places in `web/public` (#525); entry `<key>.<layer>`.
    const { terrainBundle, terrainKey } = presentationAssets();
    const bundle = bundleUrl(terrainBundle);
    const descriptor = JSON.parse(await retainedBundle(`terrain:${bundle}:descriptor`,
      () => readBundleAttachment(bundle, "terrain-descriptor", `${terrainKey}.grass`, "default"))) as Descriptor;
    const loaded = await Promise.allSettled(LAYERS.map((layer) => retainedBundle(`terrain:${bundle}:${layer}`,
      () => loadBundleGltfs(bundle, [`${terrainKey}.${layer}`]))));
    // A zone replaced while the bundle loaded keeps nothing (#1005).
    if (this.#disposed) { return false; }
    loaded.forEach((result, index) => {
      const layer = LAYERS[index]!;
      if (result.status === "rejected") {
        console.error(`The Greyhaven terrain bundle has no ${layer} layer: ${String(result.reason)}`);
        return;
      }
      let source: THREE.MeshStandardMaterial | null = null;
      result.value[0]!.scene.traverse((object) => {
        if (!source && object instanceof THREE.Mesh && object.material instanceof THREE.MeshStandardMaterial) { source = object.material; }
      });
      const declared = descriptor.layers?.find((entry) => entry.layer === layer);
      const mean = declared?.meanColor;
      if (!source || !mean) { return; }
      const material = source as THREE.MeshStandardMaterial;
      for (const texture of [material.map, material.normalMap, material.roughnessMap, material.metalnessMap, material.aoMap]) {
        if (texture) { this.#textures.add(texture); }
      }
      const variants = [
        { key: layer, overlay: false, far: false },
        { key: `${layer}-overlay`, overlay: true, far: false },
      ];
      if (layer === "rock") { variants.push({ key: "rock-far", overlay: false, far: true }); }
      for (const { key, overlay, far } of variants) {
        const textured = new LitMaterial({
          baseColor: mean.map((channel, index) => groundTint()[index]! / Math.max(channel, 1e-3)) as [number, number, number],
          alpha: overlay ? OVERLAY_ALPHA : 1,
          baseColorTexture: material.map,
          normalMapTexture: far ? null : material.normalMap,
          metallicRoughnessTexture: material.roughnessMap ?? material.metalnessMap,
          occlusionTexture: far ? null : material.aoMap,
          metallic: 0,
          perceptualRoughness: 1,
          alphaMode: overlay ? "mask" : "opaque",
          alphaCutoff: MASK_CUTOFF,
          sampling: layerSampling(layer, declared.sampling, overlay),
        });
        this.#materials.get(key)?.dispose();
        this.#materials.set(key, textured);
        const batch = this.#batches.get(key);
        if (batch) { batch.mesh.material = textured; }
      }
      this.#textured.add(layer);
    });
    this.setAnisotropy(this.#anisotropy, true);
    return LAYERS.every((layer) => this.#textured.has(layer));
  }

  /**
   * Releases what the ground owns for its zone (#1005): its batches, its flat and textured materials and the terrain
   * stream's WASM handle. The retained terrain textures stay for a revisit. Later calls do nothing.
   */
  dispose(): void {
    if (this.#disposed) { return; }
    this.#disposed = true;
    for (const batch of this.#batches.values()) { batch.mesh.dispose(); }
    this.#batches.clear();
    for (const material of this.#materials.values()) { material.dispose(); }
    this.#materials.clear();
    this.#near.clear();
    freeHandle(this.#stream);
    this.root.clear();
  }

  /**
   * Anisotropic filtering of the layers' textures (the graphics preset's `textureAnisotropy`, #1383; three caps it at
   * what the context offers): sharper ground at a glancing view for more texture reads. A change uploads them again.
   */
  setAnisotropy(anisotropy: number, force = false): void {
    if (anisotropy === this.#anisotropy && !force) return;
    this.#anisotropy = anisotropy;
    for (const texture of this.#textures) {
      if (texture.anisotropy === anisotropy) continue;
      texture.anisotropy = anisotropy;
      texture.needsUpdate = true;
    }
  }

  /** Acceptance state: the ground batches, which layers are textured, and the tiles' levels. */
  observe(): { layers: string[]; textured: string[]; tiles: number; near: number; resident: number } {
    return {
      layers: [...this.#batches.keys()], textured: [...this.#textured], tiles: this.#levels.length,
      near: this.#levels.reduce((sum, level) => sum + level, 0), resident: this.#near.size,
    };
  }
}
