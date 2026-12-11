import { spawn } from 'node:child_process';
import { mkdir, mkdtemp, readdir, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join, relative } from 'node:path';
import { createInterface } from 'node:readline';
import { Readable } from 'node:stream';
import { createHash } from 'node:crypto';
import { isDeepStrictEqual } from 'node:util';
import { copyReusedProduct } from './asset-reuse.ts';

export const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
export const save = (path, value) => writeFile(path, JSON.stringify(value, null, 2) + '\n');

async function readDiagnostics(stream, notify) {
  let tail = '';
  for await (const line of createInterface({ input: Readable.fromWeb(stream), crlfDelay: Infinity })) {
    tail = (tail + line + '\n').slice(-2800);
    notify(line);
  }
  return tail;
}

export async function command(argv, options = {}, notify) {
  const child = Bun.spawn(argv, { ...options, stdout: 'pipe', stderr: 'pipe' });
  const [code, stdout, stderr] = await Promise.all([child.exited, new Response(child.stdout).text(), notify ? readDiagnostics(child.stderr, notify) : new Response(child.stderr).text()]);
  if (code !== 0) throw new Error(`${argv[0]} exited with code ${code}: ${(stderr || stdout).slice(-2800)}`);
  return stdout.trim();
}

export function terrainWorker(config, out) {
  const child = spawn('uv', ['run', '--locked', '--script', config.atlas, 'r077-workflow-worker',
    '--out', out, '--public', config.public, '--asset-tooling', config.assets], { cwd: config.repo, stdio: ['pipe', 'pipe', 'pipe'] });
  const ended = new Promise((resolve, reject) => {
    child.once('error', reject);
    child.once('close', resolve);
  });
  // An absent executable can close stdout before the first reply.
  ended.catch(() => {});
  let diagnostics = '';
  child.stderr.setEncoding('utf8').on('data', chunk => { diagnostics = (diagnostics + chunk).slice(-3000); });
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  return {
    async stage(request) {
      await new Promise((resolve, reject) => child.stdin.write(JSON.stringify(request) + '\n', error => error ? reject(error) : resolve()));
      const next = await lines.next();
      if (next.done) throw new Error(`Terrain worker stopped (${await ended}): ${diagnostics}`);
      const reply = JSON.parse(next.value);
      if (!reply.ok) throw new Error(reply.error ?? 'Terrain worker failed');
      return reply.metrics;
    },
    async close() {
      child.stdin.end();
      await ended;
    },
  };
}

const kits = [
  { key: 'greyhaven.terrain', mode: 'terrainMaterial', script: 'build-greyhaven-terrain.ts',
    recipe: data => ({ layers: { forest: { normalScale: data.forestNormalScale } } }) },
  { key: 'greyhaven-meadow.kit' },
  { key: 'greyhaven-old-growth.kit', mode: 'oldGrowthKit', script: 'build-greyhaven-old-growth.ts',
    workspace: 'greyhaven-old-growth', args: () => [], release: 'greyhaven-old-growth' },
  { key: 'greyhaven-trees.kit', growthInput: 'growth', script: 'build-greyhaven-trees.ts',
    workspace: 'greyhaven-trees',
    args: value => value?.includeAlders ? ['--simulated-only', '--include-piece', 'alder'] : ['--simulated-only'],
    settings: value => ({ seedOffset: value.seedOffset, branchAngleMultiplier: value.branchAngleMultiplier,
      ...(value.crownShape && { crownShape: value.crownShape }),
      ...(value.foliageShape && { foliageShape: value.foliageShape }) }) },
  { key: 'woodland-bushes.kit', growthInput: 'shrubGrowth', script: 'build-woodland-bushes.ts',
    workspace: 'woodland-bushes', args: () => [], settings: value => ({ seedOffset: value.seedOffset, spreadMultiplier: value.spreadMultiplier }) },
];

const floorKit = 'outpost-floor.kit';
const gardenBed = 'settlement.props.vegetable-bed';
const haystack = 'settlement.props.haystack';
const cottageTableKey = 'settlement.props.table';
const cottageHearthKey = 'settlement.props.hearth';
const settlementPropScript = 'build-settlement-props.ts';
const cottageFurniture = ['bed', 'table', 'chair', 'chest'];
const workroomFurniture = ['loom', 'spinning-wheel'];
const furnitureKeys = [...cottageFurniture, ...workroomFurniture].map(prop => 'settlement.props.' + prop);

// Paths are relative to the completed run and name archives produced by the kit CLIs.
export function assetProducts(sources) {
  return [...kits.map(kit => kit.key), floorKit, gardenBed, haystack, ...furnitureKeys, cottageHearthKey].filter(key => sources?.[key]?.source === 'rebuilt').map(key => ({
    key, archive: `assets/${key}/${key}.tar`, recipe: `assets/${key}/recipe.json`,
    sha256: sources[key].archiveSha256,
  }));
}

export function houseProducts(houses = []) {
  return houses.map(house => {
    if (!/^house-0[1-3]$/.test(house.id) || house.glb !== house.id + '.glb' || house.recipe !== house.id + '.recipe.json') {
      throw new Error('Invalid regional house product');
    }
    return { key: house.id, archive: house.glb, recipe: house.recipe, sha256: house.sha256[house.glb] };
  });
}

export function candidateProducts(candidate) {
  return [...assetProducts(candidate?.supportingAssets), ...houseProducts(candidate?.houseOutputs)];
}

// Materialize just the category receiving new kits. Never extract into the fetched tree.
async function overlayCategory(base, root, category, replacements, sibling = false) {
  const branch = join(root, category);
  const link = (source, name, parent) => symlink(sibling ? relative(parent, source) : source, join(parent, name));
  await mkdir(branch, { recursive: true });
  for (const entry of await readdir(base)) {
    if (entry !== category) await link(join(base, entry), entry, root);
  }
  for (const entry of await readdir(join(base, category))) {
    if (!replacements.includes(entry)) await link(join(base, category, entry), entry, branch);
  }
}

async function unpackProduct(bundle, key, dir, verified) {
  const tar = join(bundle, key + '.tar');
  const recipe = verified?.recipe ?? JSON.parse(await readFile(join(bundle, 'recipe.json'), 'utf8'));
  const archiveSha256 = verified?.archiveSha256 ?? sha256(await readFile(tar));
  await mkdir(dir);
  await command(['tar', '-xf', tar, '-C', dir, '--no-same-owner']);
  return { recipe, archiveSha256 };
}

async function verifySource(dir, key, built) {
  const manifest = await readFile(join(dir, 'manifest.json'));
  const ref = JSON.parse(await readFile(join(dir, 'export.ref.json'), 'utf8'));
  if (ref.sha256 !== sha256(manifest) || ref.byteLength !== manifest.length) throw new Error('Stale bundle manifest: ' + key);
  return { source: built ? 'rebuilt' : 'published', manifestSha256: ref.sha256, ...built };
}

async function stageReusedProduct(reuse, key, bundle, dir, report) {
  await mkdir(bundle, { recursive: true });
  const expected = await copyReusedProduct(reuse, key, bundle);
  const built = await unpackProduct(bundle, key, dir, expected);
  const source = await verifySource(dir, key, { ...built, reusedFrom: reuse.id });
  if (source.manifestSha256 !== expected.manifestSha256) {
    throw new Error('Reused bundle manifest differs from the saved run: ' + key);
  }
  report('Reusing ' + key + ' from the saved run');
  return source;
}

async function buildSupportingAsset(config, stage, dir, report, { key, script, args = [], label, reusable, verifyRecipe }, reuse) {
  const bundle = join(stage, 'assets', key);
  const previous = reuse?.sources.get(key);
  if (previous && reusable(previous.recipe)) return stageReusedProduct(reuse, key, bundle, dir, report);
  await mkdir(bundle);
  report('Building ' + label + ' with Asset Tooling');
  const result = JSON.parse(await command(['bun', join(config.assets, 'scripts', script), '--out', bundle, ...args],
    { cwd: config.assets }, report));
  const built = await unpackProduct(bundle, key, dir);
  if (result.tarSha256 !== built.archiveSha256) throw new Error(label + ' archive hash mismatch');
  if (verifyRecipe && !verifyRecipe(built.recipe)) {
    throw new Error(label + ' recipe differs from the requested settings');
  }
  return verifySource(dir, key, built);
}

export async function prepareFloorKit(config, stage, base, report, reuse) {
  const publicRoot = join(stage, 'assets', 'house-public');
  await overlayCategory(base, publicRoot, 'buildings', [floorKit], base !== config.public);
  const source = await buildSupportingAsset(config, stage, join(publicRoot, 'buildings', floorKit), report, {
    key: floorKit, script: 'build-outpost-floor.ts', label: 'the Outpost timber floor',
    reusable: recipe => recipe.schema === 'outpost-floor-recipe-v1',
  }, reuse);
  return { publicRoot, sources: { [floorKit]: source } };
}

async function resolveCottageTable(config, settings) {
  const catalog = JSON.parse(await command(['bun', join(config.assets, 'scripts', settlementPropScript), 'catalog'],
    { cwd: config.assets }));
  const schema = catalog.assets?.find(asset => asset.key === cottageTableKey)?.parameterSchema;
  if (catalog.schema !== 'settlement-prop-catalog-v1' || schema?.['x-opt-in'] !== true || !schema.properties) {
    throw new Error('Configured cottage tables require furniture settings in the Asset Tooling settlement catalogue');
  }
  const defaults = Object.fromEntries(Object.entries(schema.properties).map(([field, definition]) => [field, definition.default]));
  return { ...defaults, ...settings };
}

export async function prepareSettlementProps(config, stage, base, report,
  { kitchenGarden, hayMeadow, gardenCropSeed, furnishHouses, cottageTable, houseHearth, weave }, reuse) {
  const selected = [];
  if (kitchenGarden) {
    selected.push({ key: gardenBed, args: ['--prop', 'vegetable-bed', '--crop-seed', String(gardenCropSeed)],
      label: 'the Greyhaven vegetable bed' });
  }
  if (hayMeadow) {
    selected.push({ key: haystack, args: ['--prop', 'haystack'], label: 'the Greyhaven haystack' });
  }
  let tableRecipe;
  if (furnishHouses) {
    selected.push(...cottageFurniture.map(prop => ({
      key: 'settlement.props.' + prop, args: ['--prop', prop], label: 'the Greyhaven cottage ' + prop,
    })));
    if (cottageTable !== undefined) {
      tableRecipe = await resolveCottageTable(config, cottageTable);
      selected.find(prop => prop.key === cottageTableKey).args.push('--settings', JSON.stringify(cottageTable));
    }
    if (houseHearth) {
      selected.push({ key: cottageHearthKey, args: ['--prop', 'hearth'], label: 'the Greyhaven cooking hearth' });
    }
  }
  if (weave) {
    selected.push(...workroomFurniture.map(prop => ({
      key: 'settlement.props.' + prop, args: ['--prop', prop], label: 'the Greyhaven ' + prop,
    })));
  }
  if (!selected.length) {
    return { publicRoot: base, sources: {} };
  }
  const publicRoot = join(stage, 'assets', 'settlement-public');
  await overlayCategory(base, publicRoot, 'scenery', selected.map(prop => prop.key), base !== config.public);
  const sources = {};
  for (const prop of selected) {
    const dir = join(publicRoot, 'scenery', prop.key);
    const matchesRecipe = recipe => recipe.schema === 'settlement-prop-recipe-v1'
      && recipe.prop === prop.args[1] && recipe.cropSeed === (prop.key === gardenBed ? gardenCropSeed : undefined)
      && (prop.key !== cottageTableKey || isDeepStrictEqual(recipe.furniture, tableRecipe));
    sources[prop.key] = await buildSupportingAsset(config, stage, dir, report, {
      ...prop, script: settlementPropScript,
      verifyRecipe: prop.key === cottageTableKey ? matchesRecipe : undefined,
      reusable: recipe => matchesRecipe(recipe) && (prop.key !== gardenBed || reuse?.dressParameters.gardenCropSeed === gardenCropSeed),
    }, reuse);
  }
  return { publicRoot, sources };
}

export async function prepareAssets(config, out, data, report, growth, shrubGrowth, reuse) {
  const growthInputs = { growth, shrubGrowth };
  const activeKits = kits.filter(kit => !kit.growthInput || growthInputs[kit.growthInput]);
  const selected = activeKits.filter(kit => kit.growthInput || (kit.mode && data[kit.mode] === 'rebuild'));
  let publicRoot = config.public;
  if (selected.length) {
    publicRoot = join(out, 'assets', 'public');
    await overlayCategory(config.public, publicRoot, 'scenery', selected.map(kit => kit.key));
  }
  const sources = {};
  for (const kit of activeKits) {
    const dir = join(publicRoot, 'scenery', kit.key);
    let built;
    if (selected.includes(kit)) {
      const bundle = join(out, 'assets', kit.key);
      const previous = reuse?.sources.get(kit.key);
      const growthInput = growthInputs[kit.growthInput];
      const settings = kit.growthInput ? kit.settings(growthInput) : undefined;
      const buildArgs = kit.args?.(growthInput);
      const reusedGrowth = kit.growthInput && reuse?.assetInputs[kit.growthInput];
      const reusable = kit.growthInput
        ? reusedGrowth && isDeepStrictEqual(kit.settings(reusedGrowth), settings)
          && isDeepStrictEqual(kit.args(reusedGrowth), buildArgs)
          && isDeepStrictEqual(previous?.buildArgs ?? kit.args(), buildArgs)
        : previous && reuse?.assetParameters[kit.mode] === data[kit.mode]
          && (kit.release ? previous.recipe.release === kit.release : isDeepStrictEqual(kit.recipe(data), previous.recipe));
      if (previous && reusable) {
        sources[kit.key] = await stageReusedProduct(reuse, kit.key, bundle, dir, report);
        if (settings) await save(join(bundle, 'growth-settings.json'), settings);
        if (buildArgs) sources[kit.key].buildArgs = buildArgs;
        continue;
      }
      report('Building ' + kit.key + ' with Asset Tooling');
      await mkdir(bundle, { recursive: true });
      const recipeFile = join(bundle, 'recipe.json');
      if (kit.workspace) {
        const settingsFile = kit.growthInput ? join(bundle, 'growth-settings.json') : '';
        if (settingsFile) await save(settingsFile, settings);
        const workspace = join(config.out, '.asset-workspaces', kit.workspace);
        await mkdir(workspace, { recursive: true });
        await command(['flock', join(workspace, '.build.lock'), 'bun', join(import.meta.dir, 'grow-kit.mjs'),
          config.assets, workspace, settingsFile, bundle, kit.script, kit.key, ...buildArgs],
        { cwd: config.repo }, report);
      } else {
        await save(recipeFile, kit.recipe(data));
        const tmp = await mkdtemp(join(bundle, 'tmp-'));
        try {
          await command(['bun', join(config.assets, 'scripts', kit.script), '--out', bundle, '--recipe', recipeFile],
            { cwd: config.assets, env: { ...process.env, TMPDIR: tmp } });
        } finally { await rm(tmp, { recursive: true, force: true }); }
      }
      built = await unpackProduct(bundle, kit.key, dir);
      if (buildArgs) built.buildArgs = buildArgs;
    }
    sources[kit.key] = await verifySource(dir, kit.key, built);
  }
  return { publicRoot, sources };
}
