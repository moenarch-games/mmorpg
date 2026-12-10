import { expect, test } from 'bun:test';
import { Vector3 } from 'three';
import { entranceCamera } from './house-camera';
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
