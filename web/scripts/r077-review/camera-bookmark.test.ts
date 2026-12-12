import { expect, test } from 'bun:test';
import { cameraFragment, readCameraFragment } from './camera-bookmark';

test('a saved world-space camera can replay against a variant without the subject', () => {
  const pose = { eye: [20, 2.375, -9], target: [5, 1, 0] } as const;
  const fragment = cameraFragment('hay-meadow', { eye: [...pose.eye], target: [...pose.target] });
  expect(readCameraFragment(fragment)).toEqual({ view: 'hay-meadow', pose });
});

test('named viewpoints still work when a camera link is absent or invalid', () => {
  for (const suffix of ['', '?camera=1,2', '?camera=1,2,,3,4,5', '?camera=1,2,3,1,2,3',
    '?camera=Infinity,1,2,3,4,5', '?camera=1e8,1,2,3,4,5']) {
    expect(readCameraFragment('town' + suffix)).toEqual({ view: 'town' });
  }
});
