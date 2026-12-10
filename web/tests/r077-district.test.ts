import { expect, test } from 'bun:test';
import { AnimationClip, Bone, Group, QuaternionKeyframeTrack } from 'three';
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
  const [resident] = townResidents(region, [{ rig: 'male', id: figure.name, name: 'Dara', role: 'Steward', dialogue: '', route }],
    new Map([['male', [new AnimationClip('Walk_Loop', 1, []), new AnimationClip('Idle_Loop', 1, [])]]]));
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

test('binds original bone names and holds route position while paused', () => {
  const region = new Group();
  const resident = new Group(); resident.name = 'resident_forge_01';
  const bone = new Bone(); bone.name = 'Head_7'; bone.userData.name = 'Head';
  resident.add(bone); region.add(resident);
  const track = () => new QuaternionKeyframeTrack('Head.quaternion', [0, 1], [0, 0, 0, 1, 0, .7071068, 0, .7071068]);
  const animations = [new AnimationClip('Idle_Loop', 1, [track()]), new AnimationClip('Walk_Loop', 1, [track()])];
  const people = townResidents(region, [{rig: 'female', id: 'resident_forge_01', name: 'Cora', role: 'Smith', dialogue: '', route: [[0, 0, 0], [10, 0, 0]]}], new Map([['female', animations]]));
  const person = people[0]!;
  person.advance(.5, true);
  const held = resident.position.clone();
  expect(bone.quaternion.y).toBeGreaterThan(0);
  person.advance(.3, true);
  expect(resident.position.equals(held)).toBe(true);
  person.advance(1);
  expect(resident.position.equals(held)).toBe(false);
});
