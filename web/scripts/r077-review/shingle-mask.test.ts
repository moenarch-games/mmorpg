import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { mkdtemp, mkdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { shingleMask } from './shingle-mask';

test('embeds the mask bound to timber shingles and checks the published digest', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'r077-mask-'));
  const root = join(dir, 'buildings/outpost.kit');
  const hash = (bytes: string) => createHash('sha256').update(bytes).digest('hex');
  try {
    expect(await shingleMask(dir, .6)).toBeUndefined();
    const scenePath = 'scenes/outpost.kit.wear-masks/default.gltf';
    const bytes = 'synthetic mask payload';
    const path = 'resources/' + hash(bytes) + '.ktx2';
    const uri = '../../' + path;
    const scene = JSON.stringify({
      textures: [{ extensions: { KHR_texture_basisu: { source: 0 } } }],
      images: [{ uri }],
      materials: [{ name: 'outpost-wear-shingle', pbrMetallicRoughness: { baseColorTexture: { index: 0 } } }],
    });
    await mkdir(join(root, 'scenes/outpost.kit.wear-masks'), { recursive: true });
    await mkdir(join(root, 'resources'));
    await writeFile(join(root, 'manifest.json'), JSON.stringify({ assets: [] }));
    expect(await shingleMask(dir, .6)).toBeUndefined();
    await writeFile(join(root, scenePath), scene);
    await writeFile(join(root, path), bytes);
    await writeFile(join(root, 'manifest.json'), JSON.stringify({ assets: [{
      key: 'outpost.kit.wear-masks', variant: 'default', path: scenePath, sha256: hash(scene),
      resources: [{ path, uri, mediaType: 'image/ktx2', sha256: hash(bytes) }],
    }] }));
    expect(await shingleMask(dir, 0)).toEqual({ variation: 0, mask: Buffer.from(bytes).toString('base64') });
    await writeFile(join(root, path), 'altered');
    await expect(shingleMask(dir, .6)).rejects.toThrow('digest mismatch');
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
