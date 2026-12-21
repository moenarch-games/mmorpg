import { Box3, Vector3 } from 'three';
import { housePlan, type HouseSite } from './house-plan';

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

/** Stand on the boards and look back at the threshold. Base the eye offset on
 * the fitted floor so a narrow cottage and a longhouse use the same camera. */
export function interiorCamera(site: HouseSite, floor: NonNullable<HouseSite['floor']>) {
  const door = new Vector3(...floor.threshold);
  const front = new Vector3(Math.sin(site.yaw), 0, Math.cos(site.yaw));
  const side = new Vector3(front.z, 0, -front.x);
  const corners = floor.outline.map(([x, z]) => new Vector3(x - door.x, 0, z - door.z));
  const depths = corners.map(point => -point.dot(front));
  const widths = corners.map(point => point.dot(side));
  const middle = (Math.min(...widths) + Math.max(...widths)) / 2;
  const lateral = middle < -0.01 ? Math.max(-1.3, Math.min(...widths) / 2) : Math.min(1.3, Math.max(...widths) / 2);
  const eye = door.clone().addScaledVector(front, -Math.min(3, Math.max(...depths) / 2)).addScaledVector(side, lateral);
  eye.y = floor.elevation + 1.62;
  door.y = floor.elevation + 0.66;
  return { target: door, offset: eye.sub(door) };
}

export function workroomCamera(workroom: NonNullable<HouseSite['workroom']>, elevation: number, yaw: number) {
  const outward = new Vector3(Math.cos(yaw), 0, -Math.sin(yaw))
    .multiplyScalar(workroom.side === 'right' ? 1 : -1);
  const eye = new Vector3(...workroom.passage).addScaledVector(outward, .45);
  eye.y = elevation + 1.62;
  const target = new Box3().setFromPoints(workroom.footprint.map(([x, z]) => new Vector3(x, elevation + 1.10, z)))
    .getCenter(new Vector3());
  target.addScaledVector(outward, .75);
  return { target, offset: eye.sub(target) };
}

export function weavingCamera(site: HouseSite, workroom: NonNullable<HouseSite['workroom']>, elevation: number) {
  const base = workroomCamera(workroom, elevation, site.yaw);
  const stations = housePlan(site).stations;
  if (!stations.length) return base;
  const c = Math.cos(site.yaw), s = Math.sin(site.yaw);
  const positions = stations.map(({ position: [x, , z] }) =>
    new Vector3(site.position[0] + x * c + z * s, elevation + 1.05, site.position[2] - x * s + z * c));
  const target = new Box3().setFromPoints(positions).getCenter(new Vector3());
  return { target, offset: base.target.add(base.offset).sub(target) };
}

export function exteriorCamera(site: HouseSite, tower: boolean) {
  const target = new Vector3(...site.position);
  const outward = new Vector3(...site.approach).sub(target).setY(0).normalize();
  const offset = outward.clone().multiplyScalar(tower ? 23 : 15);
  offset.addScaledVector(new Vector3(outward.z, 0, -outward.x), 7);
  offset.y = tower ? 10 : 5;
  target.y += tower ? 4 : 1.8;
  const attachment = site.workroom?.footprint ?? site.porchFootprint;
  if (!attachment?.length) return { target, offset };
  const attachmentCenter = new Box3().setFromPoints(attachment.map(([x, z]) => new Vector3(x, target.y, z)))
    .getCenter(new Vector3());
  const front = new Vector3(Math.sin(site.yaw), 0, Math.cos(site.yaw));
  const side = new Vector3(front.z, 0, -front.x);
  const direction = side.dot(attachmentCenter.clone().sub(target)) >= 0 ? 1 : -1;
  offset.copy(front).multiplyScalar(12).addScaledVector(side, direction * 16);
  offset.y = 7;
  return { target, offset, attachmentCenter };
}
