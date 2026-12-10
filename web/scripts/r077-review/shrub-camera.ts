import { Box3, BufferGeometry, Matrix4, Mesh, Raycaster, Vector3, type Object3D, type PerspectiveCamera } from 'three';

type Sightline = (offset: Vector3) => Vector3[];

/** Prepare the triangles of a large static surface that a sightline could reach. */
function localOccluder(node: Object3D, sightlines: Box3): Object3D {
  if (!(node instanceof Mesh) || node.type !== 'Mesh' || node.children.length ||
      node.raycast !== Mesh.prototype.raycast || Array.isArray(node.material) || node.morphTargetInfluences) return node;
  const { geometry, matrixWorld } = node;
  const { index, drawRange } = geometry;
  if (!index || index.count < 24_000 || matrixWorld.determinant() === 0) return node;

  // Transform the entire envelope, including any plant sample beyond the eye
  // orbit. The local X/Z bounds are conservative under rotation and scaling.
  const local = sightlines.clone().applyMatrix4(new Matrix4().copy(matrixWorld).invert()).expandByScalar(1e-6);
  const position = geometry.getAttribute('position');
  const indices: number[] = [];
  const start = Math.max(0, drawRange.start);
  const end = Math.min(index.count, start + drawRange.count);
  for (let i = start; i + 2 < end; i += 3) {
    const a = index.getX(i), b = index.getX(i + 1), c = index.getX(i + 2);
    const ax = position.getX(a), bx = position.getX(b), cx = position.getX(c);
    if ((ax < local.min.x && bx < local.min.x && cx < local.min.x) ||
        (ax > local.max.x && bx > local.max.x && cx > local.max.x)) continue;
    const az = position.getZ(a), bz = position.getZ(b), cz = position.getZ(c);
    if ((az < local.min.z && bz < local.min.z && cz < local.min.z) ||
        (az > local.max.z && bz > local.max.z && cz > local.max.z)) continue;
    indices.push(a, b, c);
  }

  // Keep the original material, winding and object-space vertices so Three
  // retains its exact triangle intersection and face-culling rules.
  const nearby = new BufferGeometry().setAttribute('position', position).setIndex(indices);
  if (!geometry.boundingSphere) geometry.computeBoundingSphere();
  nearby.boundingSphere = geometry.boundingSphere;
  nearby.boundingBox = geometry.boundingBox;
  const proxy = new Mesh(nearby, node.material);
  proxy.matrixWorld.copy(matrixWorld);
  proxy.layers.mask = node.layers.mask;
  return proxy;
}

/** Frame the subject from the road side when possible and orbit past obstructions. */
function clearOffset(region: Object3D, target: Vector3, forward: Vector3, distance: number,
  include: (node: Object3D) => boolean, samples: Sightline) {
  // Filter whole instance tiles once. Test actual triangles only between the eye and the subject.
  const window = new Box3().setFromCenterAndSize(target, new Vector3().setScalar(distance * 2));
  const bounds = new Box3();
  const neighbours = region.children.filter(child => include(child) && bounds.setFromObject(child).intersectsBox(window));
  const axis = new Vector3(0, 1, 0);
  const sightlines = new Box3();
  const views = [];
  for (const pitch of [forward.y, .18]) {
    const start = forward.clone().setY(pitch).normalize().multiplyScalar(distance);
    for (const turn of [0, 1, -1, 2, -2, 3, -3, 4]) {
      const offset = start.clone().applyAxisAngle(axis, turn * Math.PI / 4);
      const eye = target.clone().add(offset);
      const points = samples(offset);
      sightlines.expandByPoint(eye);
      for (const point of points) sightlines.expandByPoint(point);
      views.push({ eye, offset, points });
    }
  }
  const occluders = neighbours.map(node => localOccluder(node, sightlines));
  const ray = new Raycaster();
  let best = forward.clone().normalize().multiplyScalar(distance);
  let fewest = Infinity;
  for (const { eye, offset, points } of views) {
    let blocked = 0;
    for (const sample of points) {
      const direction = sample.clone().sub(eye);
      ray.far = direction.length();
      ray.set(eye, direction.normalize());
      if (ray.intersectObjects(occluders, true).length) blocked++;
      if (blocked >= fewest) break;
    }
    if (!blocked) return offset;
    if (blocked < fewest) { fewest = blocked; best = offset; }
  }
  return best;
}

export function shrubCamera(specimen: Object3D, region: Object3D, towardRoad: Vector3, camera: PerspectiveCamera) {
  const box = new Box3().setFromObject(specimen);
  const target = box.getCenter(new Vector3());
  const size = box.getSize(new Vector3());
  const tangent = Math.tan(camera.fov * Math.PI / 360);
  const halfSpan = Math.max(size.y, Math.hypot(size.x, size.z) / camera.aspect) / 2;
  const distance = halfSpan * 1.15 / tangent + size.length() / 2;
  const offset = clearOffset(region, target, towardRoad.setY(.42), distance, child => child !== specimen, offset => {
    const right = offset.clone().cross(new Vector3(0, 1, 0)).normalize().multiplyScalar(Math.min(size.x, size.z) * .24);
    return [target, target.clone().add(right), target.clone().sub(right)];
  });
  return { target, offset, height: size.y };
}

export function shrubPatchOffset(region: Object3D, target: Vector3, towardRoad: Vector3, distance: number, roots: Vector3[]) {
  const plants = roots.map(root => root.clone().add(new Vector3(0, .8, 0)));
  return clearOffset(region, target, towardRoad.setY(.55), distance,
    child => !child.userData.publishedScene?.startsWith('scenery/woodland-bushes.kit/'), () => plants);
}
