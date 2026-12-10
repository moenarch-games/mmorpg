import { Box3, Vector3 } from 'three';
import type { HouseSite } from './house-plan';

/** Look back into the opening from a standing position outside the mouth.
 * Keep enough of the two jambs in frame on a narrow display. */
export function entranceCamera(site: HouseSite, aspect: number) {
  const target = new Vector3(...(site.entry?.threshold ?? site.approach));
  const eye = new Vector3(...(site.entry?.mouth ?? site.approach));
  const front = new Vector3(Math.sin(site.yaw), 0, Math.cos(site.yaw));
  const distance = Math.max(4.5, 2.8 / aspect);
  eye.addScaledVector(front, distance).addScaledVector(new Vector3(front.z, 0, -front.x), distance * 0.32);
  eye.y += 1.65;
  target.y += 1.15;
  return { target, offset: eye.sub(target) };
}

export function exteriorCamera(site: HouseSite, tower: boolean) {
  const target = new Vector3(...site.position);
  const outward = new Vector3(...site.approach).sub(target).setY(0).normalize();
  const offset = outward.clone().multiplyScalar(tower ? 23 : 15);
  offset.addScaledVector(new Vector3(outward.z, 0, -outward.x), 7);
  offset.y = tower ? 10 : 5;
  target.y += tower ? 4 : 1.8;
  if (!site.porchFootprint?.length) return { target, offset };
  const canopy = new Box3().setFromPoints(site.porchFootprint.map(([x, z]) => new Vector3(x, target.y, z)));
  const porch = canopy.getCenter(new Vector3());
  const front = new Vector3(Math.sin(site.yaw), 0, Math.cos(site.yaw));
  const side = new Vector3(front.z, 0, -front.x);
  const direction = side.dot(porch.clone().sub(target)) >= 0 ? 1 : -1;
  offset.copy(front).multiplyScalar(12).addScaledVector(side, direction * 16);
  offset.y = 7;
  return { target, offset, porch };
}
