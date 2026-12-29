import { LitMaterial, type LitMaterialParameters } from '@moritzbrantner/three-lighting';
import { foliage, foliageCard } from '@moritzbrantner/three-lighting/kits';
import { DoubleSide, Mesh, MeshStandardMaterial, type Material, type Object3D, type Texture } from 'three';

type Specimen = { model: string; unscaledHeight?: number };

const grownPath = /^scenery\/greyhaven-trees\.kit\/scenes\/(greyhaven-trees\.kit\.(?:oak|beech|alder)(?:-[23])?)\/(?:default|lod1|lod2)\.gltf$/;
const oldGrowthPath = /^scenery\/greyhaven-old-growth\.kit\/scenes\/greyhaven-old-growth\.kit\.ancient-(?:oak|beech|yew)\/(?:default|lod1)\.gltf$/;

/** Match the published lighting conventions for grown trees and old-growth leaf cards. */
export function applyWoodlandMaterials(region: Object3D, specimens: readonly Specimen[]): boolean {
  const heights = new Map(specimens.map(tree => [tree.model, tree.unscaledHeight]));
  const materials = new Map<string, LitMaterial>();
  let animated = false;
  region.traverse(object => {
    if (!(object instanceof Mesh)) return;
    let ancestor: Object3D | null = object;
    let model: string | undefined;
    let oldGrowth = false;
    while (ancestor) {
      const source = ancestor.userData.publishedScene;
      if (typeof source === 'string') {
        model = grownPath.exec(source)?.[1];
        oldGrowth = oldGrowthPath.test(source);
        if (model || oldGrowth) break;
      }
      ancestor = ancestor.parent;
    }
    const height = model && heights.get(model);
    if (!oldGrowth && (!height || !Number.isFinite(height) || height <= 0)) return;
    const replace = (source: Material) => {
      if (!(source instanceof MeshStandardMaterial)) return source;
      if (oldGrowth ? source.name !== 'Greyhaven_Old_Growth_Foliage'
        : !/^Greyhaven_Trees_(?:Leaves$|Bark$|Wood\.|Twigs\.)/.test(source.name)) return source;
      const key = source.uuid + '/' + (height || 'old-growth');
      let lit = materials.get(key);
      if (!lit) {
        const channel = (texture: Texture | null) => texture?.channel === 1 ? 'uv1' as const : 'uv0' as const;
        const mr = source.roughnessMap ?? source.metalnessMap;
        const base: LitMaterialParameters = {
          baseColor: [source.color.r, source.color.g, source.color.b], alpha: source.opacity,
          baseColorTexture: source.map, baseColorChannel: channel(source.map),
          alphaMode: source.transparent ? 'blend' : source.alphaTest > 0 ? 'mask' : 'opaque',
          alphaCutoff: source.alphaTest || 0.5, doubleSided: source.side === DoubleSide,
          metallic: source.metalness, perceptualRoughness: source.roughness,
          metallicRoughnessTexture: mr, metallicRoughnessChannel: channel(mr),
          normalMapTexture: source.normalMap, normalMapChannel: channel(source.normalMap),
          normalMapSpace: source.userData.normalMapSpace === 'object' ? 'object' : 'tangent',
          occlusionTexture: source.aoMap, occlusionChannel: channel(source.aoMap),
          emissive: [source.emissive.r * source.emissiveIntensity, source.emissive.g * source.emissiveIntensity,
            source.emissive.b * source.emissiveIntensity],
          emissiveTexture: source.emissiveMap, emissiveChannel: channel(source.emissiveMap),
        };
        lit = new LitMaterial(height ? foliage(base, { height, weights: 'attribute' }) : foliageCard(base));
        lit.name = source.name;
        materials.set(key, lit);
      }
      animated ||= Boolean(height);
      return lit;
    };
    object.material = Array.isArray(object.material) ? object.material.map(replace) : replace(object.material);
  });
  return animated;
}
