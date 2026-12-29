import { expect, test } from 'bun:test';
import { Vector3 } from 'three';
import { entranceCamera, interiorCamera, weavingCamera, workroomCamera } from './house-camera';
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

test('the workroom study stands at the passage and looks into the fitted room', () => {
  const room: NonNullable<HouseSite['workroom']> = {
    side: 'right', footprint: [[3, 10], [3, 7], [7, 7], [7, 10]], passage: [4, 8, 10],
  };
  const { target, offset } = workroomCamera(room, 8.02, Math.PI / 2);
  expect(target.distanceTo(new Vector3(5, 9.12, 7.75))).toBeLessThan(1e-8);
  expect(target.clone().add(offset).distanceTo(new Vector3(4, 9.64, 9.55))).toBeLessThan(1e-8);
});

test('the weaving-room view aims between the rotated stations from the fitted passage', () => {
  const site: HouseSite = {
    position: [10, 4, 20], yaw: Math.PI / 2, footprint: [], walkFromRoad: [], approach: [14, 4, 22],
    parts: [{ name: 'furniture-loom', position: [4, 0, -2] },
      { name: 'furniture-spinning-wheel', position: [5, 0, 0] }],
  };
  const room: NonNullable<HouseSite['workroom']> = {
    side: 'right', footprint: [[8, 17], [8, 14], [12, 14], [12, 17]], passage: [10, 4, 17], use: 'weaving',
  };
  const { target, offset } = weavingCamera(site, room, 4.02);
  expect(target.distanceTo(new Vector3(9, 5.07, 15.5))).toBeLessThan(1e-8);
  expect(target.clone().add(offset).distanceTo(new Vector3(10, 5.64, 16.55))).toBeLessThan(1e-8);
});
