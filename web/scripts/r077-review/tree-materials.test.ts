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
