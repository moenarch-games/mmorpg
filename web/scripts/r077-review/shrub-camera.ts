import { Box3, Raycaster, Vector3, type Object3D, type PerspectiveCamera } from 'three';

type Sightline = (offset: Vector3) => Vector3[];

/** Frame the subject from the road side when possible and orbit past obstructions. */
function clearOffset(region: Object3D, target: Vector3, forward: Vector3, distance: number,
  include: (node: Object3D) => boolean, samples: Sightline) {
  // Filter whole instance tiles once. Test actual triangles only between the eye and the subject.
  const window = new Box3().setFromCenterAndSize(target, new Vector3().setScalar(distance * 2));
  const bounds = new Box3();
  const neighbours = region.children.filter(child => include(child) && bounds.setFromObject(child).intersectsBox(window));
  const ray = new Raycaster();
  const axis = new Vector3(0, 1, 0);
  let best = forward.clone().normalize().multiplyScalar(distance);
  let fewest = Infinity;
  for (const pitch of [forward.y, .18]) {
    const start = forward.clone().setY(pitch).normalize().multiplyScalar(distance);
    for (const turn of [0, 1, -1, 2, -2, 3, -3, 4]) {
      const offset = start.clone().applyAxisAngle(axis, turn * Math.PI / 4);
      const eye = target.clone().add(offset);
      let blocked = 0;
      for (const sample of samples(offset)) {
        const direction = sample.clone().sub(eye);
        ray.far = direction.length();
        ray.set(eye, direction.normalize());
        if (ray.intersectObjects(neighbours, true).length) blocked++;
        if (blocked >= fewest) break;
      }
      if (!blocked) return offset;
      if (blocked < fewest) { fewest = blocked; best = offset; }
    }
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
