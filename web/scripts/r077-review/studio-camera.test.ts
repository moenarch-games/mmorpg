import { expect, test } from 'bun:test';
import { readSetCamera, setCameraMessage } from './studio-camera';

test('accepts only finite three-component camera poses from the comparison page', () => {
  expect(readSetCamera({ type: setCameraMessage, position: [1, 2, 3], target: [4, 5, 6] }))
    .toEqual({ position: [1, 2, 3], target: [4, 5, 6] });
  for (const data of [null, 'pose', { type: 'other', position: [1, 2, 3], target: [4, 5, 6] },
    { type: setCameraMessage, position: [1, 2], target: [4, 5, 6] },
    { type: setCameraMessage, position: [1, 2, Infinity], target: [4, 5, 6] },
    { type: setCameraMessage, position: [1, 2, '3'], target: [4, 5, 6] }]) {
    expect(readSetCamera(data)).toBeUndefined();
  }
});
