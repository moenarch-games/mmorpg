import { DEFAULT_WATER, WaterMaterial } from '@moritzbrantner/three-lighting';
import { expect, test } from 'bun:test';
import { FrontSide, Group, Mesh, MeshStandardMaterial, PerspectiveCamera, PlaneGeometry, Texture } from 'three';
import { reviewWater } from './water';

test('a legacy snapshot keeps its baked water material and geometry', () => {
  const region = new Group();
  const material = new MeshStandardMaterial();
  const surface = new Mesh(new PlaneGeometry(4, 4), material);
  surface.name = 'Atlas_water';
  region.add(surface);

  expect(reviewWater(region, false)).toBeUndefined();
  expect(surface.material).toBe(material);
});

test('the surveyed water uses the shared outdoor pass above its opaque bed', () => {
  const region = new Group();
  const geometry = new PlaneGeometry(4, 4).rotateX(-Math.PI / 2);
  const legacyMaterial = new MeshStandardMaterial();
  const surface = new Mesh(geometry, legacyMaterial);
  surface.name = 'Atlas_water';
  surface.castShadow = true;
  const bedMaterial = new MeshStandardMaterial({ map: new Texture() });
  const bed = new Mesh(geometry, bedMaterial);
  bed.name = 'Atlas_water_bed';
  bed.position.y = -0.5;
  const unrelated = new Mesh(geometry, legacyMaterial);
  region.add(surface, bed, unrelated);

  const water = reviewWater(region, true);
  const material = surface.material;
  if (!water || !(material instanceof WaterMaterial)) {
    throw new Error('Expected the surveyed surface to use WaterMaterial');
  }
  expect(material.water).toEqual(DEFAULT_WATER);
  expect(material.side).toBe(FrontSide);
  expect(surface.geometry).toBe(geometry);
  expect(surface.castShadow).toBe(false);
  expect(surface.userData.notShadowCaster).toBe(true);
  expect(bed.material).toBe(bedMaterial);
  expect(bed.material.transparent).toBe(false);
  expect(unrelated.material).toBe(legacyMaterial);

  const camera = new PerspectiveCamera(60, 1, 0.1, 100);
  camera.position.set(0, 3, 5);
  camera.lookAt(0, 0, 0);
  expect(water.render(camera, true, () => expect(surface.visible).toBe(true))).toBe(true);
  expect(water.render(camera, false, () => expect(surface.visible).toBe(false))).toBe(false);
  camera.lookAt(0, 3, 6);
  expect(water.render(camera, true, () => expect(surface.visible).toBe(false))).toBe(false);
  camera.position.set(0, -0.25, 0);
  camera.lookAt(0, 0, 0);
  expect(water.render(camera, true, () => expect(surface.visible).toBe(false))).toBe(false);
  expect(surface.visible).toBe(true);
});
