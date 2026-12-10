import { spawn } from 'node:child_process';
import { mkdir, mkdtemp, readdir, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { Readable } from 'node:stream';
import { createHash } from 'node:crypto';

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
  { key: 'greyhaven-trees.kit', generatedTrees: true },
  { key: 'woodland-bushes.kit', generatedShrubs: true },
];

// Paths are relative to the completed run and name archives produced by the kit CLIs.
export function assetProducts(sources) {
  return kits.filter(kit => sources?.[kit.key]?.source === 'rebuilt').map(({ key }) => ({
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

// A private release tree overrides only kits rebuilt by this workflow. Other
// kits resolve to the original fetched files and keep their producer identities.
export async function prepareAssets(config, out, data, report, growth, shrubGrowth) {
  const activeKits = kits.filter(kit => (!kit.generatedTrees || growth) && (!kit.generatedShrubs || shrubGrowth));
  const selected = activeKits.filter(kit => kit.generatedTrees || kit.generatedShrubs || (kit.mode && data[kit.mode] === 'rebuild'));
  let publicRoot = config.public;
  if (selected.length) {
    publicRoot = join(out, 'assets', 'public');
    const scenery = join(publicRoot, 'scenery');
    await mkdir(scenery, { recursive: true });
    for (const entry of await readdir(config.public)) {
      if (entry !== 'scenery') await symlink(join(config.public, entry), join(publicRoot, entry));
    }
    for (const entry of await readdir(join(config.public, 'scenery'))) {
      if (!selected.some(kit => kit.key === entry)) await symlink(join(config.public, 'scenery', entry), join(scenery, entry));
    }
  }
  const sources = {};
  for (const kit of activeKits) {
    const dir = join(publicRoot, 'scenery', kit.key);
    let built;
    if (selected.includes(kit)) {
      report('Building ' + kit.key + ' with Asset Tooling');
      const bundle = join(out, 'assets', kit.key);
      await mkdir(bundle, { recursive: true });
      const recipeFile = join(bundle, 'recipe.json');
      if (kit.generatedTrees) {
        const settings = { seedOffset: growth.seedOffset, branchAngleMultiplier: growth.branchAngleMultiplier };
        const settingsFile = join(bundle, 'growth-settings.json');
        await save(settingsFile, settings);
        const workspace = join(config.out, '.asset-workspaces', 'greyhaven-trees');
        await mkdir(workspace, { recursive: true });
        await command(['flock', join(workspace, '.build.lock'), 'bun', join(import.meta.dir, 'grow-trees.mjs'),
          config.assets, workspace, settingsFile, bundle], { cwd: config.repo }, line => {
          if (line.startsWith('[greyhaven-trees] ')) report(line.slice('[greyhaven-trees] '.length));
        });
      } else if (kit.generatedShrubs) {
        const settingsFile = join(bundle, 'growth-settings.json');
        await save(settingsFile, { seedOffset: shrubGrowth.seedOffset, spreadMultiplier: shrubGrowth.spreadMultiplier });
        const workspace = join(config.out, '.asset-workspaces', 'woodland-bushes');
        await mkdir(workspace, { recursive: true });
        await command(['flock', join(workspace, '.build.lock'), 'bun', join(import.meta.dir, 'grow-shrubs.mjs'),
          config.assets, workspace, settingsFile, bundle], { cwd: config.repo }, report);
      } else {
        await save(recipeFile, kit.recipe(data));
        const tmp = await mkdtemp(join(bundle, 'tmp-'));
        try {
          await command(['bun', join(config.assets, 'scripts', kit.script), '--out', bundle, '--recipe', recipeFile],
            { cwd: config.assets, env: { ...process.env, TMPDIR: tmp } });
        } finally { await rm(tmp, { recursive: true, force: true }); }
      }
      const recipe = JSON.parse(await readFile(recipeFile, 'utf8'));
      const tar = join(bundle, kit.key + '.tar');
      const digest = sha256(await readFile(tar));
      await mkdir(dir);
      await command(['tar', '-xf', tar, '-C', dir, '--no-same-owner']);
      built = { recipe, archiveSha256: digest };
    }
    const manifest = await readFile(join(dir, 'manifest.json'));
    const ref = JSON.parse(await readFile(join(dir, 'export.ref.json'), 'utf8'));
    if (ref.sha256 !== sha256(manifest) || ref.byteLength !== manifest.length) throw new Error('Stale bundle manifest: ' + kit.key);
    sources[kit.key] = { source: built ? 'rebuilt' : 'published', manifestSha256: ref.sha256, ...built };
  }
  return { publicRoot, sources };
}
