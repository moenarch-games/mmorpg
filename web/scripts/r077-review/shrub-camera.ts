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

const up = new Vector3(0, 1, 0);

function shrubOffsets(forward: Vector3, distance: number) {
  return [forward.y, .18].flatMap(pitch => {
    const start = forward.clone().setY(pitch).normalize().multiplyScalar(distance);
    return [0, 1, -1, 2, -2, 3, -3, 4].map(turn => start.clone().applyAxisAngle(up, turn * Math.PI / 4));
  });
}

/** Try the preferred eye first, then choose the angle with the fewest blocked samples. */
function clearOffset(region: Object3D, target: Vector3, offsets: Vector3[],
  include: (node: Object3D) => boolean, samples: Sightline, window?: Box3) {
  const sightlines = new Box3();
  const views = offsets.map(offset => {
    const eye = target.clone().add(offset);
    const points = samples(offset);
    sightlines.expandByPoint(eye);
    for (const point of points) sightlines.expandByPoint(point);
    return { eye, offset, points };
  });
  const bounds = new Box3();
  const neighbours = region.children.filter(child => include(child) && bounds.setFromObject(child).intersectsBox(window ?? sightlines));
  const occluders = neighbours.map(node => localOccluder(node, sightlines));
  const ray = new Raycaster();
  let best = offsets[0]!;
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
  const window = new Box3().setFromCenterAndSize(target, new Vector3().setScalar(distance * 2));
  const offset = clearOffset(region, target, shrubOffsets(towardRoad.setY(.42), distance), child => child !== specimen, offset => {
    const right = offset.clone().cross(up).normalize().multiplyScalar(Math.min(size.x, size.z) * .24);
    return [target, target.clone().add(right), target.clone().sub(right)];
  }, window);
  return { target, offset, height: size.y };
}

export function shrubPatchOffset(region: Object3D, target: Vector3, towardRoad: Vector3, distance: number, roots: Vector3[]) {
  const plants = roots.map(root => root.clone().add(new Vector3(0, .8, 0)));
  const window = new Box3().setFromCenterAndSize(target, new Vector3().setScalar(distance * 2));
  return clearOffset(region, target, shrubOffsets(towardRoad.setY(.55), distance),
    child => !child.userData.publishedScene?.startsWith('scenery/woodland-bushes.kit/'), () => plants, window);
}

/** Pick the patch nearest a surveyed water vertex, in the horizontal plane. */
export function streamsidePatch<T extends { positions: [number, number, number][] }>(patches: T[], surface: Object3D) {
  surface.updateWorldMatrix(true, true);
  const points: Vector3[] = [];
  surface.traverse(node => {
    if (!(node instanceof Mesh)) return;
    const positions = node.geometry.getAttribute('position');
    for (let i = 0; i < positions.count; i++) {
      points.push(new Vector3().fromBufferAttribute(positions, i).applyMatrix4(node.matrixWorld));
    }
  });
  let best: { patch: T; water: Vector3; distance: number } | undefined;
  for (const patch of patches) {
    if (patch.positions.length < 2) continue;
    const centre = new Box3().setFromPoints(patch.positions.map(point => new Vector3(...point))).getCenter(new Vector3());
    for (const water of points) {
      const distance = (centre.x - water.x) ** 2 + (centre.z - water.z) ** 2;
      if (!best || distance < best.distance) best = { patch, water, distance };
    }
  }
  return best;
}

/** Survey shrubs obliquely across their nearest water. */
export function streamsidePatchOffset(region: Object3D, target: Vector3, landward: Vector3, distance: number, roots: Vector3[]) {
  const direction = landward.clone().setY(0).normalize();
  if (!direction.lengthSq()) direction.set(0, 0, 1);
  const offsets = [3, -3, 2, -2].map(turn =>
    direction.clone().applyAxisAngle(up, turn * Math.PI / 4).multiplyScalar(distance).setY(8));
  const window = new Box3().setFromCenterAndSize(target, new Vector3().setScalar(distance * 2 + 2));
  return clearOffset(region, target, offsets,
    child => !child.userData.publishedScene?.startsWith('scenery/woodland-bushes.kit/'),
    () => roots.map(root => root.clone().addScaledVector(up, .8)), window);
}

/** Find an approach-side view of the entrance, wall span and roof. */
export function buildingOffset(building: Object3D, region: Object3D, target: Vector3, preferred: Vector3, approach: Vector3, porch?: Vector3) {
  const box = new Box3().setFromObject(building);
  if (box.isEmpty()) return preferred;
  const centre = box.getCenter(new Vector3());
  const size = box.getSize(new Vector3());
  const door = approach.clone().addScaledVector(up, Math.min(1.2, size.y * .28));
  const outward = approach.clone().sub(target).setY(0);
  const towardPorch = porch?.clone().sub(target).setY(0);
  const offsets = [preferred, ...[0, 4, 8].flatMap(rise =>
    [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5]
      .filter(turn => rise || turn)
      .map(turn => preferred.clone().applyAxisAngle(up, turn * Math.PI / 8).addScaledVector(up, rise))
      .filter(offset => offset.dot(outward) > 0 && (!towardPorch || offset.dot(towardPorch) > 0)))];
  return clearOffset(region, target, offsets, node => node !== building && node.visible, offset => {
    const right = offset.clone().cross(up).normalize();
    const halfWidth = (Math.abs(right.x) * size.x + Math.abs(right.z) * size.z) / 2;
    const wall = centre.clone().setY(box.min.y + size.y * .35);
    const roof = centre.clone().setY(box.min.y + size.y * .82);
    return [...(porch ? [porch] : []), door, wall, roof,
      wall.clone().addScaledVector(right, halfWidth * .85), wall.clone().addScaledVector(right, -halfWidth * .85),
      roof.clone().addScaledVector(right, halfWidth * .65), roof.clone().addScaledVector(right, -halfWidth * .65)];
  });
}
