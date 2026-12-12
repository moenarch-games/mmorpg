import { expect, test } from 'bun:test';
import { housePlan } from './house-plan';

test('drawing a turned house in its own frame retains the re-entrant corner and road end', () => {
  const view = housePlan({
    position: [10, 9, 20], yaw: Math.PI / 2,
    footprint: [[10, 20], [10, 16], [11, 16], [11, 17], [13, 17], [13, 20]],
    porchFootprint: [[10, 17], [10, 16], [11, 16], [11, 17]],
    parts: [{ name: 'footing-1', position: [1, 0, 2] }, { name: 'footing-2', position: [2, 0, 2] }],
    foundations: [{ name: 'footing-1', depthMetres: .5 }, { name: 'footing-2', depthMetres: 1 }],
    approach: [13, 9, 18], walkFromRoad: [[18, 12, 18], [13, 9, 18]],
  });
  const round = (point: number[]) => point.map(v => Math.round(v) || 0);
  expect(view.footprint.map(round)).toEqual([[0, 0], [4, 0], [4, 1], [3, 1], [3, 3], [0, 3]]);
  expect(view.porch.map(round)).toEqual([[3, 0], [4, 0], [4, 1], [3, 1]]);
  expect(view.walk.map(round)).toEqual([[2, 8], [2, 3]]);
  expect(round(view.approach)).toEqual([2, 3]);
  expect(view.deepFootings).toEqual([{ point: [2, 2], depth: 1 }]);
});

test('the recessed entrance is distinct from the covered outline on a turned footprint', () => {
  const ring: [number, number][] = [[14, 21], [14, 19], [13, 19], [13, 21]];
  const plan = housePlan({
    position: [10, 0, 20], yaw: Math.PI / 2,
    approach: [13, 0, 20], walkFromRoad: [], footprint: [[14, 17], [14, 23], [6, 23], [6, 17]],
    enclosedFootprint: [[14, 17], [14, 19], [13, 19], [13, 21], [14, 21], [14, 23], [6, 23], [6, 17]],
    entry: { mouth: [14, 0, 20], threshold: [13, 0, 20], depth: 1, footprint: ring },
  });
  const rounded = (p: number[]) => p.map(n => Math.round(n));
  expect(plan.recess.map(rounded)).toEqual([[-1, 4], [1, 4], [1, 3], [-1, 3]]);
  expect(plan.enclosed.length).toBe(8);
  expect(plan.footprint.length).toBe(4);
});
