import { expect, test } from 'bun:test';
import { Box3, BoxGeometry, Frustum, Group, Matrix4, Mesh, PerspectiveCamera, Vector3 } from 'three';
import { buildingOffset, shrubCamera, shrubPatchOffset, streamsidePatch, streamsidePatchOffset } from './shrub-camera';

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

test('large surface prefilter picks the same angles as direct triangle raycasts', () => {
  const region = new Group();
  const surface = new Mesh(new BoxGeometry(4, 9, .8, 80, 80, 2));
  surface.position.set(.3, 0, 3.2);
  surface.rotation.y = Math.PI / 8;
  surface.scale.set(1.2, 1, .75);
  const specimen = new Mesh(new BoxGeometry(1.8, 2.5, 1.8));
  region.add(surface, specimen);
  region.updateMatrixWorld(true);
  const camera = new PerspectiveCamera(43, .48, .35, 9000);
  const target = new Vector3(0, 1, 0);
  const plants = [new Vector3(-1, 0, 0), new Vector3(1, 0, 0), new Vector3(5, 0, 1)];
  const towardWall = () => new Vector3(0, 0, 1);
  const cast = () => [
    shrubCamera(specimen, region, towardWall(), camera).offset.toArray(),
    shrubPatchOffset(region, target, towardWall(), 4, plants).toArray(),
    shrubPatchOffset(region, target, towardWall(), 8, plants).toArray(),
  ];

  const accelerated = cast();
  // Retain Three's unmodified triangle loop and bypass the local prefilter.
  surface.raycast = (ray, hits) => Mesh.prototype.raycast.call(surface, ray, hits);
  expect(accelerated).toEqual(cast());
  region.remove(surface);
  expect(accelerated).not.toEqual(cast());
});

test('building preserves a clear approach and repositions past a neighbouring gable', () => {
  const subject = new Mesh(new BoxGeometry(10, 5, 6));
  subject.position.y = 2.5;
  const region = new Group().add(subject);
  const target = new Vector3(0, 1.8, 0);
  const approach = new Vector3(0, 0, 3.5);
  const preferred = new Vector3(7, 5, 15);
  expect(buildingOffset(subject, region, target, preferred, approach)).toEqual(preferred);

  const gable = new Mesh(new BoxGeometry(5, 12, 4));
  gable.position.set(6, 3, 10);
  region.add(gable);
  const offset = buildingOffset(subject, region, target, preferred, approach);
  expect(offset).not.toEqual(preferred);
  expect(offset.z).toBeGreaterThan(0);

  gable.visible = false;
  expect(buildingOffset(subject, region, target, preferred, approach)).toEqual(preferred);
});

test('streamside patch camera surveys from above the water', () => {
  const region = new Group();
  const target = new Vector3(0, .8, 0);
  const roots = [new Vector3(-1, 0, 0), new Vector3(1, 0, 0)];
  const facing = () => new Vector3(0, 0, 1);
  expect(streamsidePatchOffset(region, target, facing(), 8, roots).y).toBeCloseTo(8);
  const trunk = new Mesh(new BoxGeometry(3, 10, .5));
  trunk.position.z = 3;
  region.add(trunk);
  region.updateMatrixWorld(true);
  const offset = streamsidePatchOffset(region, target, facing(), 8, roots);
  expect(offset.x).not.toBe(0);
  expect(offset.y + target.y).toBeCloseTo(8.8);
});

test('streamside inspection selects the closest patch to transformed water geometry', () => {
  const surface = new Mesh(new BoxGeometry(2, 1, 2));
  surface.position.set(20, 0, 0);
  const patches = [
    { positions: [[0, 0, 0], [1, 0, 0]] as [number, number, number][] },
    { positions: [[17, 0, 0], [18, 0, 0]] as [number, number, number][] },
  ];
  expect(streamsidePatch(patches, surface)?.patch).toBe(patches[1]);
});
