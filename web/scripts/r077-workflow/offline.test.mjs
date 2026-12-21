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
    const kits = {
      'outpost-floor.kit': { material: 'planks' },
      'settlement.props.vegetable-bed': { cropSeed: 23 },
      'settlement.props.haystack': { style: 'thatched' },
    };
    const products = [];
    const supportingAssets = {};
    for (const [key, recipe] of Object.entries(kits)) {
      const dir = join('assets', key);
      const archive = join(dir, key + '.tar');
      const recipePath = join(dir, 'recipe.json');
      await mkdir(join(root, dir), { recursive: true });
      await writeFile(join(root, archive), key);
      await writeFile(join(root, recipePath), JSON.stringify(recipe));
      products.push({ key, archive: '/runs/run/' + archive, recipe: '/runs/run/' + recipePath, sha256: digest(key) });
      supportingAssets[key] = { recipe };
    }
    await writeFile(join(root, 'workflow.receipt.json'), JSON.stringify({ documentSha256: digest(workflow), evidence: { results: {
      dress: { outputs: { candidate: { supportingAssets } } },
      verify: { outputs: { verified: { kind: 'r077.verified', candidateSha256: digest(region) } } },
      viewer: { outputs: { viewer: { file: 'explore.html', sha256: digest(viewer) } } },
    } } }));
    await writeFile(join(root, 'unlisted-secret'), 'excluded');
    const archive = await offlineDistrict(out, id, products);
    const names = await command(['unzip', '-Z1', archive]);
    expect(names).toContain('region.glb');
    for (const product of products) {
      expect(names).toContain(product.archive.replace('/runs/run/', ''));
      expect(names).toContain(product.recipe.replace('/runs/run/', ''));
    }
    const cropRecipe = 'assets/settlement.props.vegetable-bed/recipe.json';
    const replay = await command(['unzip', '-p', archive, cropRecipe]);
    expect(JSON.parse(replay)).toEqual({ cropSeed: 23 });
    await writeFile(join(root, cropRecipe), '{}');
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
