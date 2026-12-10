import { expect, test } from 'bun:test';
import { housePlan } from './house-plan';

test('drawing a turned house in its own frame retains the re-entrant corner and road end', () => {
  const view = housePlan({
    position: [10, 9, 20], yaw: Math.PI / 2,
    footprint: [[10, 20], [10, 16], [11, 16], [11, 17], [13, 17], [13, 20]],
    porchFootprint: [[10, 17], [10, 16], [11, 16], [11, 17]],
    approach: [13, 9, 18], walkFromRoad: [[18, 12, 18], [13, 9, 18]],
  });
  const round = (point: number[]) => point.map(v => Math.round(v) || 0);
  expect(view.footprint.map(round)).toEqual([[0, 0], [4, 0], [4, 1], [3, 1], [3, 3], [0, 3]]);
  expect(view.porch.map(round)).toEqual([[3, 0], [4, 0], [4, 1], [3, 1]]);
  expect(view.walk.map(round)).toEqual([[2, 8], [2, 3]]);
  expect(round(view.approach)).toEqual([2, 3]);
});
