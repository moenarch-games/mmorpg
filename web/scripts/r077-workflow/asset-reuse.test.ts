import { expect, test } from 'bun:test';
import { createHash, randomUUID } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rename, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { copyReusedProduct, loadAssetReuse } from './asset-reuse';

const key = 'greyhaven-trees.kit';
const archive = key + '.tar';
const manifest = '{}';
const digest = (data: string | Buffer) => createHash('sha256').update(data).digest('hex');

async function withPriorRun(
  run: (fixture: { out: string; id: string; product: string; destination: string }) => Promise<void>,
) {
  const out = await mkdtemp(join(tmpdir(), 'r077-asset-reuse-'));
  try {
    const id = randomUUID();
    const root = join(out, 'runs', id);
    const product = join(root, 'assets', key);
    const destination = join(out, 'copy');
    await Promise.all([mkdir(product, { recursive: true }), mkdir(destination)]);
    await writeFile(join(out, 'manifest.json'), manifest);
    const tar = Bun.spawnSync(['tar', '-cf', join(product, archive), '-C', out, 'manifest.json']);
    expect(tar.exitCode).toBe(0);
    const archiveSha256 = digest(await readFile(join(product, archive)));
    const recipe = { key };
    await writeFile(join(product, 'recipe.json'), JSON.stringify(recipe));
    await writeFile(join(root, 'workflow.receipt.json'), JSON.stringify({
      evidence: {
        runId: id,
        results: {
          'my-asset-node': {
            status: 'succeeded',
            inputs: { growth: { seedOffset: 4 } },
            outputs: { assets: { kind: 'r077.assets', sources: {
              [key]: { source: 'rebuilt', archiveSha256, manifestSha256: digest(manifest), recipe },
            } } },
          },
          'my-dress-node': {
            status: 'succeeded',
            outputs: { candidate: { kind: 'r077.candidate', sha256: { 'region.glb': digest('candidate') } } },
          },
          'my-verify-node': {
            status: 'succeeded',
            outputs: { verified: { kind: 'r077.verified', candidateSha256: digest('candidate') } },
          },
        },
      },
      measurements: {
        'my-asset-node': { parameters: { terrainMaterial: 'published' } },
        'my-dress-node': { parameters: { hamletSize: 1 } },
      },
      assetOutputs: [{ key, archive: 'assets/' + key + '/' + archive, recipe: 'assets/' + key + '/recipe.json', sha256: archiveSha256 }],
    }));
    await run({ out, id, product, destination });
  } finally {
    await rm(out, { recursive: true, force: true });
  }
}

test('reads prior run settings and copies the receipt-matched product', async () => {
  await withPriorRun(async ({ out, id, product, destination }) => {
    const snapshot = await loadAssetReuse(out, id);
    const lineage = JSON.stringify({ producer: 'asset-tooling' });
    await writeFile(join(product, 'lineage.json'), lineage);
    expect(snapshot.assetInputs).toEqual({ growth: { seedOffset: 4 } });
    expect(snapshot.assetParameters).toEqual({ terrainMaterial: 'published' });
    expect(snapshot.dressParameters).toEqual({ hamletSize: 1 });
    const copied = await copyReusedProduct(snapshot, key, destination);
    expect(copied.recipe).toEqual({ key });
    expect(await readFile(join(destination, archive))).toEqual(await readFile(join(product, archive)));
    expect(await readFile(join(destination, 'lineage.json'), 'utf8')).toBe(lineage);
  });
});

test('rejects a changed archive or recipe', async () => {
  await withPriorRun(async ({ out, id, product, destination }) => {
    const snapshot = await loadAssetReuse(out, id);
    await writeFile(join(product, 'recipe.json'), '{"changed":true}');
    await expect(copyReusedProduct(snapshot, key, destination)).rejects.toThrow('recipe mismatch');
    await writeFile(join(product, archive), 'changed');
    const secondDestination = join(out, 'second-copy');
    await mkdir(secondDestination);
    await expect(copyReusedProduct(snapshot, key, secondDestination)).rejects.toThrow('archive hash mismatch');
  });
});

test('rejects invalid run IDs and product paths reached through a symlink', async () => {
  await withPriorRun(async ({ out, id, product, destination }) => {
    await expect(loadAssetReuse(out, '../other-run')).rejects.toThrow('run UUID');
    const snapshot = await loadAssetReuse(out, id);
    const moved = join(out, 'moved-product');
    await rename(product, moved);
    await symlink(moved, product);
    await expect(copyReusedProduct(snapshot, key, destination)).rejects.toThrow('regular R077 run directory');
  });
});
