import { LitMaterial } from '@moritzbrantner/three-lighting';
import { expect, test } from 'bun:test';
import { DoubleSide, Group, Mesh, MeshStandardMaterial, Texture } from 'three';
import { applyWoodlandMaterials } from './tree-materials';

test('old-growth cutouts keep the producer normals and sampled alpha on both faces', () => {
  const atlas = new Texture();
  const leaves = new MeshStandardMaterial({
    name: 'Greyhaven_Old_Growth_Foliage', map: atlas, side: DoubleSide, alphaTest: .5,
  });
  const bark = new MeshStandardMaterial({ name: 'Greyhaven_Old_Growth_Bark' });
  const ancientOak = new Group();
  ancientOak.userData.publishedScene =
    'scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit.ancient-oak/lod1.gltf';
  const oakMesh = new Mesh(undefined, [leaves, bark]);
  const unbound = new Mesh(undefined, leaves);
  const region = new Group().add(ancientOak.add(oakMesh), unbound);

  expect(applyWoodlandMaterials(region, [])).toBe(false);
  const [cutout, wood] = oakMesh.material;
  expect(cutout).toBeInstanceOf(LitMaterial);
  if (!(cutout instanceof LitMaterial)) throw new Error('Expected the foliage preset');
  expect(cutout.backFaceNormals).toBe('keep');
  expect(cutout.alphaMode).toBe('alphaToCoverage');
  expect(cutout.uniforms.baseColorTexture?.value).toBe(atlas);
  expect(wood).toBe(bark);
  expect(unbound.material).toBe(leaves);
});

test('distant grown crowns use the producer bark, vertex tint, and wind material', () => {
  const oak = new Group();
  oak.userData.publishedScene = 'scenery/greyhaven-trees.kit/scenes/greyhaven-trees.kit.oak/lod2.gltf';
  const atlas = new Texture();
  const crown = new Mesh(undefined, new MeshStandardMaterial({
    name: 'Greyhaven_Trees_Bark', map: atlas, vertexColors: true,
  }));
  oak.add(crown);
  expect(applyWoodlandMaterials(oak, [{model: 'greyhaven-trees.kit.oak', unscaledHeight: 12}])).toBe(true);
  expect(crown.material).toBeInstanceOf(LitMaterial);
  if (!(crown.material instanceof LitMaterial)) throw new Error('Expected the grown tree preset');
  expect(crown.material.alphaMode).toBe('opaque');
  expect(crown.material.uniforms.baseColorTexture?.value).toBe(atlas);
  expect(crown.material.wind?.height).toBe(12);
});

test('riparian alder leaves use the same cutout lighting and wind as other grown trees', () => {
  const alder = new Group();
  alder.userData.publishedScene = 'scenery/greyhaven-trees.kit/scenes/greyhaven-trees.kit.alder-2/lod1.gltf';
  const leaves = new Mesh(undefined, new MeshStandardMaterial({
    name: 'Greyhaven_Trees_Leaves', alphaTest: .5, side: DoubleSide,
  }));
  alder.add(leaves);
  expect(applyWoodlandMaterials(alder, [{model: 'greyhaven-trees.kit.alder-2', unscaledHeight: 11}])).toBe(true);
  expect(leaves.material).toBeInstanceOf(LitMaterial);
  if (!(leaves.material instanceof LitMaterial)) throw new Error('Expected the grown tree preset');
  expect(leaves.material.alphaMode).toBe('alphaToCoverage');
  expect(leaves.material.wind?.height).toBe(11);
});
