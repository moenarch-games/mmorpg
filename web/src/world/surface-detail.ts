import * as THREE from "three";
import { LitMaterial, type SurfaceMask } from "@moritzbrantner/three-lighting";
import { loadBundleGltfs } from "./static-bundle";

/** One glTF material's surface detail (#1745) as `mmorpg-wasm`'s `kitSurfaceDetail` gives it. */
export type SurfaceDetailMaterial = {
  detailNormal?: { key: string; uvScale: number; strength: number; fadeStart: number; fadeEnd: number };
  moss?: {
    color: [number, number, number];
    perceptualRoughness: number;
    amount: number;
    facing: number;
    softness: number;
    flatten: number;
    mask: SurfaceMask;
  };
};

/**
 * A kit's `surfaceDetail` block (#1745, `mmorpg_presentation::surface_detail`): per glTF material its detail normal and
 * moss, and per entry key its own detail repeat by material.
 */
export type KitSurfaceDetail = {
  materials: Record<string, SurfaceDetailMaterial>;
  entries: Record<string, Record<string, number>>;
};

/** Where `scripts/fetch-bundles.sh` puts the shared tiling detail maps (asset-tooling#1007). */
const BUNDLE = `${import.meta.env.BASE_URL}scenery/surface-detail/`;

/** Each detail map, loaded once for every kit: its swatch entry's normal texture, repeating. */
const maps = new Map<string, Promise<THREE.Texture>>();

function detailMap(key: string): Promise<THREE.Texture> {
  let map = maps.get(key);
  if (!map) {
    map = loadBundleGltfs(BUNDLE, [key]).then(([gltf]) => {
      let texture: THREE.Texture | null = null;
      gltf!.scene.traverse((object) => {
        if (texture || !(object instanceof THREE.Mesh)) { return; }
        texture = (object.material as THREE.MeshStandardMaterial).normalMap ?? null;
      });
      if (!texture) { throw new Error(`the surface-detail bundle's ${key} has no normal texture`); }
      const repeating = texture as THREE.Texture;
      repeating.wrapS = repeating.wrapT = THREE.RepeatWrapping;
      return repeating;
    });
    maps.set(key, map);
  }
  return map;
}

/** The `LitMaterial` of glTF `material` (`LitMaterial.fromGltf`'s fields) with `detail`'s detail normal at `uvScale` and moss. */
function detailedMaterial(material: THREE.Material, detail: SurfaceDetailMaterial, texture: THREE.Texture | null, uvScale: number): LitMaterial {
  const m = material as THREE.MeshStandardMaterial;
  const masked = !m.transparent && m.alphaTest > 0;
  const e = m.emissive;
  const strength = m.emissiveIntensity ?? 1;
  const d = detail.detailNormal;
  const lit = new LitMaterial({
    baseColor: m.color ? [m.color.r, m.color.g, m.color.b] : [1, 1, 1],
    alpha: m.opacity ?? 1,
    baseColorTexture: m.map ?? null,
    alphaMode: m.transparent ? "blend" : masked ? "mask" : "opaque",
    alphaCutoff: masked ? m.alphaTest : 0.5,
    doubleSided: m.side === THREE.DoubleSide,
    metallic: m.metalness ?? 0,
    perceptualRoughness: m.roughness ?? 1,
    metallicRoughnessTexture: m.roughnessMap ?? m.metalnessMap ?? null,
    normalMapTexture: m.normalMap ?? null,
    // A level baked from full detail keeps its normal map in object space (its glTF `extras`, #1791).
    normalMapSpace: m.userData?.["normalMapSpace"] === "object" ? "object" : "tangent",
    occlusionTexture: m.aoMap ?? null,
    emissive: e ? [e.r * strength, e.g * strength, e.b * strength] : [0, 0, 0],
    emissiveTexture: m.emissiveMap ?? null,
    detailNormal: d && texture ? { texture, uvScale, strength: d.strength, fadeStart: d.fadeStart, fadeEnd: d.fadeEnd } : null,
    moss: detail.moss ?? null,
  });
  lit.name = material.name;
  return lit;
}

/**
 * Gives the materials `detail` names in `scenes` (the entry levels `keys`, as `entry/variant`) their detail normal and
 * moss (#1745): one `LitMaterial` per glTF material and repeat, at each entry's own repeat (the kit-wide one where the
 * entry gives none), as the native client does per primitive. Other materials stay as they are.
 */
export async function applySurfaceDetail(scenes: readonly THREE.Object3D[], keys: readonly string[], detail: KitSurfaceDetail): Promise<void> {
  const mapKeys = [...new Set(Object.values(detail.materials).flatMap((m) => m.detailNormal ? [m.detailNormal.key] : []))];
  const textures = new Map(await Promise.all(mapKeys.map(async (key) => [key, await detailMap(key)] as const)));
  const made = new Map<string, LitMaterial>();
  scenes.forEach((scene, index) => {
    const entry = keys[index]!.split("/")[0]!;
    scene.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) { return; }
      const swap = (material: THREE.Material): THREE.Material => {
        const spec = detail.materials[material.name];
        if (!spec) { return material; }
        const uvScale = detail.entries[entry]?.[material.name] ?? spec.detailNormal?.uvScale ?? 1;
        const key = `${material.uuid}|${uvScale}`;
        let lit = made.get(key);
        if (!lit) {
          lit = detailedMaterial(material, spec, spec.detailNormal ? textures.get(spec.detailNormal.key) ?? null : null, uvScale);
          made.set(key, lit);
        }
        return lit;
      };
      object.material = Array.isArray(object.material) ? object.material.map(swap) : swap(object.material as THREE.Material);
    });
  });
}
