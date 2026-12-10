import { LitMaterial, type LitMaterialParameters } from '@moritzbrantner/three-lighting';
import { foliage } from '@moritzbrantner/three-lighting/kits';
import { DoubleSide, Mesh, MeshStandardMaterial, type Object3D, type Texture } from 'three';

type Specimen = { model: string; unscaledHeight?: number };

/** Apply the producer's tree-kit foliage preset only to grown-tree batches. */
export function applyGrownTreeMaterials(region: Object3D, specimens: readonly Specimen[]): boolean {
  const heights = new Map(specimens.map(tree => [tree.model, tree.unscaledHeight]));
  const materials = new Map<string, LitMaterial>();
  let applied = false;
  region.traverse(object => {
    if (!(object instanceof Mesh)) return;
    let ancestor: Object3D | null = object;
    let model: string | undefined;
    while (ancestor) {
      const source = ancestor.userData.publishedScene;
      if (typeof source === 'string') {
        model = /^scenery\/greyhaven-trees\.kit\/scenes\/(greyhaven-trees\.kit\.(?:oak|beech)(?:-[23])?)\/(?:default|lod1)\.gltf$/.exec(source)?.[1];
        if (model) break;
      }
      ancestor = ancestor.parent;
    }
    if (!model) return;
    const height = heights.get(model);
    if (!height || !Number.isFinite(height) || height <= 0) return;
    const replace = (source: import('three').Material) => {
      if (!(source instanceof MeshStandardMaterial) || !/^Greyhaven_Trees_(Leaves|Wood\.|Twigs\.)/.test(source.name)) return source;
      const key = source.uuid + '/' + height;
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
        lit = new LitMaterial(foliage(base, { height, weights: 'attribute' }));
        lit.name = source.name;
        materials.set(key, lit);
      }
      applied = true;
      return lit;
    };
    object.material = Array.isArray(object.material) ? object.material.map(replace) : replace(object.material);
  });
  return applied;
}
