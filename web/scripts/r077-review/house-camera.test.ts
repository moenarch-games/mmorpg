import { expect, test } from 'bun:test';
import { Vector3 } from 'three';
import { entranceCamera, interiorCamera } from './house-camera';
import type { HouseSite } from './house-plan';

test('a recessed threshold moves the target indoors while the eye stays on the lane side', () => {
  const common: HouseSite = { position: [10, 2, 20], yaw: Math.PI / 2, footprint: [], walkFromRoad: [], approach: [14, 2, 21] };
  const entry: NonNullable<HouseSite['entry']> = {
    mouth: [14, 2, 21], threshold: [13, 2, 21], footprint: [], depth: 1,
  };
  const flush = entranceCamera(common, 1.6);
  const recessed = entranceCamera({ ...common, entry }, 1.6);
  const eye = recessed.target.clone().add(recessed.offset);
  expect(eye.distanceTo(flush.target.clone().add(flush.offset))).toBeLessThan(1e-8);
  expect(eye.y).toBeCloseTo(3.65);
  expect(recessed.target.distanceTo(new Vector3(13, 3.15, 21))).toBeLessThan(1e-8);
  expect(eye.x).toBeGreaterThan(14);
  expect(entranceCamera({ ...common, entry }, 0.45).offset.length()).toBeGreaterThan(recessed.offset.length());
});

test('the interior eye stands on the fitted floor and faces the threshold after rotation', () => {
  const site: HouseSite = { position: [10, 4, 10], yaw: Math.PI / 2, footprint: [], walkFromRoad: [], approach: [14, 4.1, 12] };
  const floor: NonNullable<HouseSite['floor']> = { material: 'planks', elevation: 4.02, threshold: [14, 4.02, 12], outline: [[7, 7], [13.7, 7], [13.7, 13], [7, 13]] };
  const { target, offset } = interiorCamera(site, floor);
  const eye = target.clone().add(offset);
  expect(eye.x).toBeCloseTo(11);
  expect(eye.z).toBeLessThan(12);
  expect(eye.z).toBeGreaterThan(7);
  expect(eye.y).toBeCloseTo(5.64);
  expect(target.x).toBe(14);
  expect(target.z).toBe(12);
});
