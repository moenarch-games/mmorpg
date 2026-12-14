import { describe, expect, test } from 'bun:test';
import { GrassSpecies } from '@moritzbrantner/three-lighting';
import { grassSource, type GrassPayload } from '../scripts/r077-review/grass';

function fixture(): GrassPayload {
  const floats = new DataView(new ArrayBuffer(16));
  [217.25, 218.5, 216.75, 219].forEach((value, i) => floats.setFloat32(i * 4, value, true));
  const tile = {
    x: -135, z: 25, size: 10, samples: 2,
    heights: Buffer.from(floats.buffer).toString('base64'),
    coverage: Buffer.from([0, 3, 5, 7, 11, 13, 17, 19, 0, 0, 29, 0, 0, 0, 0, 31]).toString('base64'),
  };
  return {
    field: { version: 1, species: ['short', 'tall', 'clump', 'dry'], patchScale: 1.25, tiles: [tile, { ...tile, x: -120, size: 5 }] },
    species: Array.from({ length: 4 }, () => ({ ...GrassSpecies.SHORT })),
    luts: { agx: '', tonyMcMapface: '' },
  };
}

describe('r077 production grass tile adapter', () => {
  test('preserves explicit frames, world Y and native four-channel coverage', () => {
    const data = fixture();
    let range = 6;
    const source = grassSource(data, () => range);
    expect(source.frame(0)).toEqual([-135, 25, 10, 2]);
    expect(source.frame(1)).toEqual([-120, 25, 5, 2]);
    expect(Array.from(source.heights(0))).toEqual([217.25, 218.5, 216.75, 219]);
    expect(Array.from(source.coverage(0))).toEqual([0, 3, 5, 7, 11, 13, 17, 19, 0, 0, 29, 0, 0, 0, 0, 31]);
    expect(Array.from(source.update(-129, 219, 28))).toEqual([0]);
    range = 12;
    expect(Array.from(source.update(-129, 219, 28))).toEqual([0, 1]);
    expect(source.species[0]?.height).toEqual(GrassSpecies.SHORT.height.map(value => value * 1.25));
    expect(source.species[0]?.density).toEqual(GrassSpecies.SHORT.density);
  });

  test('rejects a reordered species field or truncated tile', () => {
    const data = fixture();
    const wrongOrder = { ...data, field: { ...data.field, species: ['short', 'tall', 'dry', 'clump'] } };
    expect(() => grassSource(wrongOrder, () => 6)).toThrow('Unsupported reviewed grass field');
    data.field.tiles[0]!.coverage = '';
    expect(() => grassSource(data, () => 6)).toThrow('Invalid reviewed grass tile samples');
  });
});
