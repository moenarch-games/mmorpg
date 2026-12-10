import { test, expect } from 'bun:test';
import { mkdtemp, mkdir, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { offlineDistrict } from './offline.mjs';
import { command, sha256 } from './native.mjs';

test('packages only verified artifacts and refuses changed or symlinked files', async () => {
  const out = await mkdtemp(join(tmpdir(), 'r077-offline-'));
  const id = 'run';
  const root = join(out, 'runs', id);
  await mkdir(root, { recursive: true });
  try {
    const region = 'verified region';
    const workflow = '{}';
    const viewer = 'viewer';
    const digest = value => sha256(Buffer.from(value));
    await writeFile(join(root, 'region.glb'), region);
    await writeFile(join(root, 'workflow.json'), workflow);
    await writeFile(join(root, 'workflow.html'), 'editor');
    await writeFile(join(root, 'explore.html'), viewer);
    const hashes = { 'region.glb': digest(region) };
    for (const name of ['region.png', 'track-fit.png', 'tracks.json', 'terrain.json', 'district.json']) {
      await writeFile(join(root, name), name);
      hashes[name] = digest(name);
    }
    await writeFile(join(root, 'candidate.json'), JSON.stringify({ sha256: hashes }));
    const key = 'outpost-floor.kit';
    const floorDir = join(root, 'assets', key);
    await mkdir(floorDir, { recursive: true });
    const archivePath = 'assets/' + key + '/' + key + '.tar';
    const recipePath = 'assets/' + key + '/recipe.json';
    const floor = { material: 'planks' };
    await writeFile(join(root, archivePath), 'boards');
    await writeFile(join(root, recipePath), JSON.stringify(floor));
    const products = [{ key, archive: '/runs/run/' + archivePath, recipe: '/runs/run/' + recipePath, sha256: digest('boards') }];
    await writeFile(join(root, 'workflow.receipt.json'), JSON.stringify({ documentSha256: digest(workflow), evidence: { results: {
      dress: { outputs: { candidate: { supportingAssets: { [key]: { recipe: floor } } } } },
      verify: { outputs: { verified: { kind: 'r077.verified', candidateSha256: digest(region) } } },
      viewer: { outputs: { viewer: { file: 'explore.html', sha256: digest(viewer) } } },
    } } }));
    await writeFile(join(root, 'unlisted-secret'), 'excluded');
    const archive = await offlineDistrict(out, id, products);
    const names = await command(['unzip', '-Z1', archive]);
    expect(names).toContain('region.glb');
    expect(names).toContain(archivePath);
    expect(names).toContain(recipePath);
    await writeFile(join(root, recipePath), '{}');
    await expect(offlineDistrict(out, id, products)).rejects.toThrow('recipe mismatch');
    expect(names).not.toContain('unlisted-secret');
    await writeFile(join(root, 'terrain.json'), 'changed');
    await expect(offlineDistrict(out, id, [])).rejects.toThrow('hash mismatch');
    await writeFile(join(root, 'terrain.json'), 'terrain.json');
    await writeFile(join(root, 'region.glb'), 'changed');
    await expect(offlineDistrict(out, id, [])).rejects.toThrow('hash mismatch');
    await rm(join(root, 'region.glb'));
    await symlink(join(root, 'unlisted-secret'), join(root, 'region.glb'));
    await expect(offlineDistrict(out, id, [])).rejects.toThrow('Symlink');
    expect((await readFile(archive)).length).toBeGreaterThan(0);
  } finally { await rm(out, { recursive: true, force: true }); }
});
