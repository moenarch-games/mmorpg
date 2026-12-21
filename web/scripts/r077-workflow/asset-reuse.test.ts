import { expect, test } from 'bun:test';
import { createHash, randomUUID } from 'node:crypto';
import { mkdir, mkdtemp, readFile, rename, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { copyReusedProduct, loadAssetReuse } from './asset-reuse';
import { foliageShapeSettings, readR077NodeData } from './catalog';
import { candidateProducts, prepareAssets, prepareSettlementProps } from './native.mjs';

const key = 'greyhaven-trees.kit';
const archive = key + '.tar';
const manifest = '{}';
const digest = (data: string | Buffer) => createHash('sha256').update(data).digest('hex');
const legacyArgs = ['--simulated-only'];
const alderArgs = [...legacyArgs, '--include-piece', 'alder'];
const exportRef = JSON.stringify({ sha256: digest(manifest), byteLength: manifest.length });
const growthSettings = {
  seedOffset: 4, branchAngleMultiplier: 0.9,
  crownShape: { oak: { 'Crown starts at': 0.18, 'Crown shift X': 2, 'Crown shift Y': 0, 'Crown width': 1 } },
};
const foliageShape = {
  oak: foliageShapeSettings(readR077NodeData('r077.foliage', {
    clusterSpread: 1.4, spreadVariation: 0.3, foliageDensity: 0.7, leafDroop: 25, droopVariation: 10,
  })),
};
const beechFoliage = { ...foliageShape, beech: foliageShapeSettings(readR077NodeData('r077.foliage', { foliageDensity: 0.5 })) };
type GrowthFixture = typeof growthSettings & { foliageShape?: Partial<typeof beechFoliage> };

async function withPriorRun(
  run: (fixture: { out: string; id: string; product: string; destination: string }) => Promise<void>,
  includeAlders?: boolean,
  priorSettings: GrowthFixture = growthSettings,
) {
  const out = await mkdtemp(join(tmpdir(), 'r077-asset-reuse-'));
  try {
    const id = randomUUID();
    const root = join(out, 'runs', id);
    const product = join(root, 'assets', key);
    const destination = join(out, 'copy');
    await Promise.all([mkdir(product, { recursive: true }), mkdir(destination)]);
    await writeFile(join(out, 'manifest.json'), manifest);
    await writeFile(join(out, 'export.ref.json'), exportRef);
    const tar = Bun.spawnSync(['tar', '-cf', join(product, archive), '-C', out, 'manifest.json', 'export.ref.json']);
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
            inputs: { growth: { ...priorSettings, ...(includeAlders === true && { includeAlders }) } },
            outputs: { assets: { kind: 'r077.assets', sources: {
              [key]: {
                source: 'rebuilt', archiveSha256, manifestSha256: digest(manifest), recipe,
                ...(includeAlders === true && { buildArgs: alderArgs }),
              },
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
    expect(snapshot.assetInputs).toEqual({ growth: growthSettings });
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

test.each([
  { edit: 'no change', previous: false, requested: false, shouldReuse: true },
  { edit: 'same alder selection', previous: true, requested: true, shouldReuse: true },
  { edit: 'add alders', previous: false, requested: true, shouldReuse: false },
  { edit: 'remove alders', previous: true, requested: false, shouldReuse: false },
  { edit: 'add oak foliage', previousFoliage: undefined, requestedFoliage: foliageShape, shouldReuse: false },
  { edit: 'same oak foliage', previousFoliage: foliageShape, requestedFoliage: foliageShape, shouldReuse: true },
  { edit: 'add beech foliage', previousFoliage: foliageShape, requestedFoliage: beechFoliage, shouldReuse: false },
  { edit: 'disconnect foliage', previousFoliage: foliageShape, requestedFoliage: undefined, shouldReuse: false },
])('stages trees for $edit', async ({ previous, requested, previousFoliage, requestedFoliage, shouldReuse }) => {
  const priorSettings = { ...growthSettings, ...(previousFoliage && { foliageShape: previousFoliage }) };
  const settings = { ...growthSettings, ...(requestedFoliage && { foliageShape: requestedFoliage }) };
  await withPriorRun(async ({ out, id, product }) => {
    const publicRoot = join(out, 'public');
    const producer = join(out, 'producer');
    const stage = join(out, 'stage');
    await mkdir(join(producer, 'scripts'), { recursive: true });
    for (const published of ['greyhaven.terrain', 'greyhaven-meadow.kit', 'greyhaven-old-growth.kit']) {
      const dir = join(publicRoot, 'scenery', published);
      await mkdir(dir, { recursive: true });
      await writeFile(join(dir, 'manifest.json'), manifest);
      await writeFile(join(dir, 'export.ref.json'), exportRef);
    }
    await writeFile(join(producer, 'scripts', 'build-greyhaven-trees.ts'), `
      import { copyFile } from 'node:fs/promises';
      import { join } from 'node:path';
      const [,, ...args] = process.argv;
      const out = args[args.indexOf('--out') + 1];
      const settingsAt = args.indexOf('--growth-settings');
      const settings = await Bun.file(args[settingsAt + 1]).json();
      const archive = join(out, ${JSON.stringify(archive)});
      await copyFile(${JSON.stringify(join(product, archive))}, archive);
      await Bun.write(join(out, 'recipe.json'), JSON.stringify({ flags: args.slice(0, settingsAt), settings }));
      await Bun.write(join(out, 'lineage.json'), '{}');
      console.log(JSON.stringify({ tarSha256: new Bun.CryptoHasher('sha256').update(await Bun.file(archive).arrayBuffer()).digest('hex') }));
    `);
    const reuse = await loadAssetReuse(out, id);
    const args = requested ? alderArgs : legacyArgs;
    const { sources } = await prepareAssets(
      { repo: out, out, public: publicRoot, assets: producer }, stage, {}, () => {},
      { ...settings, includeAlders: requested ?? false }, undefined, reuse,
    );
    expect(sources[key].buildArgs).toEqual(args);
    if (shouldReuse) {
      expect(sources[key].reusedFrom).toBe(id);
      expect(sources[key].recipe).toEqual({ key });
    } else {
      expect(sources[key].reusedFrom).toBeUndefined();
      expect(sources[key].recipe).toEqual({ flags: args, settings });
    }
    expect(await Bun.file(join(stage, 'assets', key, 'growth-settings.json')).json()).toEqual(settings);
  }, previous, priorSettings);
});

test('builds and reuses the cooking hearth only for furnished houses that request it', async () => {
  await withPriorRun(async ({ out, id, product }) => {
    const publicRoot = join(out, 'public');
    const producer = join(out, 'producer');
    const first = join(out, 'runs', id);
    const second = join(out, 'second');
    const third = join(out, 'third');
    const key = 'settlement.props.hearth';
    const config = { repo: out, out, public: publicRoot, assets: producer };
    await mkdir(join(publicRoot, 'scenery'), { recursive: true });
    await mkdir(join(producer, 'scripts'), { recursive: true });
    await mkdir(join(second, 'assets'), { recursive: true });
    await mkdir(join(third, 'assets'), { recursive: true });
    await writeFile(join(producer, 'scripts', 'build-settlement-props.ts'), `
      import { copyFile } from 'node:fs/promises';
      import { join } from 'node:path';
      const [,, outFlag, out, propFlag, prop, ...rest] = process.argv;
      if (outFlag !== '--out' || propFlag !== '--prop' || !prop || rest.length) throw new Error('Expected one prop');
      const archive = join(out, 'settlement.props.' + prop + '.tar');
      await copyFile(${JSON.stringify(join(product, archive))}, archive);
      await Bun.write(join(out, 'recipe.json'), JSON.stringify({ schema: 'settlement-prop-recipe-v1', prop }));
      console.log(JSON.stringify({ tarSha256: new Bun.CryptoHasher('sha256').update(await Bun.file(archive).arrayBuffer()).digest('hex') }));
    `);
    const report = () => {};
    const unfurnished = await prepareSettlementProps(config, first, publicRoot, report, { furnishHouses: false, houseHearth: true });
    expect(unfurnished.sources).toEqual({});

    const built = await prepareSettlementProps(config, first, publicRoot, report, { furnishHouses: true, houseHearth: true });
    expect(built.sources[key].recipe).toEqual({ schema: 'settlement-prop-recipe-v1', prop: 'hearth' });
    const receiptPath = join(first, 'workflow.receipt.json');
    const receipt = JSON.parse(await readFile(receiptPath, 'utf8'));
    receipt.evidence.results['my-dress-node'].outputs.candidate.supportingAssets = built.sources;
    receipt.assetOutputs.push(...candidateProducts({ supportingAssets: built.sources }));
    await writeFile(receiptPath, JSON.stringify(receipt));
    const reuse = await loadAssetReuse(out, id);

    const reused = await prepareSettlementProps(config, second, publicRoot, report, { furnishHouses: true, houseHearth: true }, reuse);
    expect(reused.sources[key].reusedFrom).toBe(id);
    expect(await readFile(join(reused.publicRoot, 'scenery', key, 'manifest.json'), 'utf8')).toBe(manifest);
    const withoutHearth = await prepareSettlementProps(config, third, publicRoot, report, { furnishHouses: true, houseHearth: false }, reuse);
    expect(withoutHearth.sources).not.toHaveProperty(key);
    expect(Object.keys(withoutHearth.sources)).toHaveLength(4);
  });
});
