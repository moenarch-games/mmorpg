import { expect, test } from 'bun:test';
import { Group } from 'three';
import { townResidents, walkingRoute, type Point } from '../scripts/r077-review/district';

test('walking distance follows the sloped street and turns at the junction', () => {
  const route = walkingRoute([[10, 0, 0], [13, 4, 0], [13, 4, 12]]);
  expect(route.length).toBe(17);
  expect(route.at(-1).toArray()).toEqual([10, 0, 0]);
  expect(route.at(2.5).toArray()).toEqual([11.5, 2, 0]);
  expect(route.at(6).toArray()).toEqual([13, 4, 1]);
  expect(route.at(18).toArray()).toEqual([13, 4, 12]);
});

test('a resident pauses at the square and retraces the same street to their door', () => {
  const region = new Group();
  const figure = new Group();
  figure.name = 'steward';
  region.add(figure);
  const route: Point[] = [[100, 8, 20], [100, 8, 30.5]];
  const [resident] = townResidents(region, [{ id: figure.name, name: 'Dara', role: 'Steward', dialogue: '', route }]);
  expect(figure.position.toArray()).toEqual(route[0]!);
  resident!.advance(10);
  expect(figure.position.toArray()).toEqual(route[1]!);
  resident!.advance(3);
  expect(figure.position.toArray()).toEqual(route[1]!);
  resident!.advance(6);
  expect(figure.position.z).toBeCloseTo(25.25);
  expect(Math.cos(figure.rotation.y)).toBeCloseTo(-1);
  resident!.advance(5);
  expect(figure.position.toArray()).toEqual(route[0]!);
});
