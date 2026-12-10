import { expect, test } from 'bun:test';
import { Box3, BoxGeometry, Frustum, Group, Matrix4, Mesh, PerspectiveCamera, Vector3 } from 'three';
import { shrubCamera, shrubPatchOffset } from './shrub-camera';

test('a wide bramble stays in the camera frustum in landscape and portrait', () => {
  const bramble = new Mesh(new BoxGeometry(3.2, 1, 2.2));
  bramble.rotation.y = Math.PI / 3;
  const region = new Group().add(bramble);
  const bounds = new Box3().setFromObject(bramble);
  for (const aspect of [1.65, .48]) {
    const camera = new PerspectiveCamera(43, aspect, .35, 9000);
    const { target, offset } = shrubCamera(bramble, region, new Vector3(1, 0, 0), camera);
    camera.position.copy(target).add(offset);
    camera.lookAt(target);
    camera.updateMatrixWorld();
    const frustum = new Frustum().setFromProjectionMatrix(new Matrix4().multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse));
    for (const x of [bounds.min.x, bounds.max.x]) for (const y of [bounds.min.y, bounds.max.y]) {
      for (const z of [bounds.min.z, bounds.max.z]) expect(frustum.containsPoint(new Vector3(x, y, z))).toBe(true);
    }
  }
});

test('patch camera rotates away from an intervening trunk while keeping its distance', () => {
  const region = new Group();
  const centre = new Vector3(0, 1, 0);
  const roots = [new Vector3(-1, 0, 0), new Vector3(1, 0, 0)];
  const facing = () => new Vector3(0, 0, 1);
  expect(shrubPatchOffset(region, centre, facing(), 8, roots).x).toBe(0);
  const trunk = new Mesh(new BoxGeometry(3, 10, .5));
  trunk.position.z = 3;
  region.add(trunk);
  region.updateMatrixWorld(true);
  const offset = shrubPatchOffset(region, centre, facing(), 8, roots);
  expect(offset.length()).toBeCloseTo(8);
  // Project each eye-to-plant segment onto the trunk's near and far faces.
  const eye = centre.clone().add(offset);
  for (const plant of roots) for (const z of [2.75, 3.25]) {
    if (eye.z >= z) expect(Math.abs(plant.x + (eye.x - plant.x) * z / eye.z)).toBeGreaterThan(1.5);
  }
  expect(offset.z).toBeLessThan(8 / Math.hypot(1, .55));
});
