import { shingleMask } from './shingle-mask';
import { createHash } from 'node:crypto';
import { join, resolve } from 'node:path';

const directory = process.argv[2];
if (!directory) throw new Error('Usage: bun web/scripts/r077-review/build.ts CANDIDATE_DIR [--public PUBLIC_DIR]');
const flag = process.argv.indexOf('--public');
if (flag !== -1 && !process.argv[flag + 1]) throw new Error('--public requires a directory');
const publicDir = resolve(flag === -1 ? join(import.meta.dir, '../../public') : process.argv[flag + 1]!);
const dir = resolve(directory);
const candidate = await Bun.file(join(dir, 'candidate.json')).json();
async function checked(name: string) {
  const data = Buffer.from(await Bun.file(join(dir, name)).arrayBuffer());
  if (createHash('sha256').update(data).digest('hex') !== candidate.sha256[name]) throw new Error('Candidate file mismatch: ' + name);
  return data;
}
const bundle = await Bun.build({ entrypoints: [join(import.meta.dir, 'view.ts')], target: 'browser', minify: true });
const [entry] = bundle.outputs;
if (!bundle.success || !entry) throw new Error(bundle.logs.join('\n'));
const model = (await checked('region.glb')).toString('base64');
const grass = await checkedGrass();
async function checkedGrass() {
  const wasmDir = join(import.meta.dir, '../../src/generated/mmorpg-wasm');
  const module = Bun.file(join(wasmDir, 'mmorpg_wasm_bg.wasm'));
  if (!await module.exists()) {
    throw new Error('Production grass species unavailable. Run bun run build:wasm in web first.');
  }
  const { initSync, grassSpecies } = await import(join(wasmDir, 'mmorpg_wasm.js'));
  initSync({ module: await module.arrayBuffer() });
  const lutRoot = join(import.meta.dir, '../../node_modules/@moritzbrantner/three-lighting/src/luts');
  const lut = async (name: string) => Buffer.from(await Bun.file(join(lutRoot, name)).arrayBuffer()).toString('base64');
  return {
    field: JSON.parse((await checked('grass-field.json')).toString()),
    species: JSON.parse(grassSpecies()),
    luts: { agx: await lut('AgX-default_contrast.ktx2'), tonyMcMapface: await lut('tony_mc_mapface.ktx2') },
  };
}
const tracks = JSON.parse((await checked('tracks.json')).toString());
const district = JSON.parse((await checked('district.json')).toString());
const map = (await checked('region.png')).toString('base64');
const fit = (await checked('track-fit.png')).toString('base64');
const clips: Record<string, string> = {};
for (const sex of ['male', 'female']) {
  const entry = candidate.scene.residentClips?.[sex];
  if (!entry || typeof entry.path !== 'string' || typeof entry.sha256 !== 'string') throw new Error('Missing resident clip identity: ' + sex);
  const clipPath = resolve(publicDir, entry.path);
  if (!clipPath.startsWith(publicDir + '/')) throw new Error('Clip path outside public directory');
  const bytes = Buffer.from(await Bun.file(clipPath).arrayBuffer());
  if (createHash('sha256').update(bytes).digest('hex') !== entry.sha256) throw new Error('Resident clip mismatch: ' + sex);
  clips[sex] = bytes.toString('base64');
}
const basisDir = join(import.meta.dir, '../../node_modules/three/examples/jsm/libs/basis');
const basis = {
  js: Buffer.from(await Bun.file(join(basisDir, 'basis_transcoder.js')).arrayBuffer()).toString('base64'),
  wasm: Buffer.from(await Bun.file(join(basisDir, 'basis_transcoder.wasm')).arrayBuffer()).toString('base64'),
};
const variationFlag = process.argv.indexOf('--shingle-variation');
const variationArg = variationFlag < 0 ? '0.6' : process.argv[variationFlag + 1];
const variation = Number(variationArg);
if (!variationArg?.trim() || !Number.isFinite(variation) || variation < 0 || variation > 1) {
  throw new Error('--shingle-variation requires a number from 0 to 1');
}
const shingles = await shingleMask(publicDir, variation);
const shell = await Bun.file(join(import.meta.dir, 'view.html')).text();
const data = JSON.stringify({ candidate, tracks, district, model, clips, basis, grass, shingles }).replaceAll('<', '\\u003c');
const lutLicenses = ['LICENSE-APACHE.bevy', 'LICENSE-MIT.bevy', 'LICENSE-MIT.tony-mc-mapface'];
const lightingLicenses = await Promise.all(lutLicenses.map(name =>
  Bun.file(join(import.meta.dir, '../../node_modules/@moritzbrantner/three-lighting/src/luts', name)).text()));
const script = (await entry.text()).replaceAll('</script', '<\\/script');
const license = await Bun.file(join(import.meta.dir, '../../node_modules/three/LICENSE')).text();
await Bun.write(join(dir, 'explore.html'), shell.replace('<!-- application -->', () =>
  '<script id="region-data" type="application/json">' + data + '</script><script type="module">' + script + '</script>')
  .replace('<!-- workflow link -->', process.argv.includes('--workflow') ? '<a class="workflow-link" href="workflow.html">Edit generation workflow</a>' : '')
  .replace('MAP_IMAGE', () => 'data:image/png;base64,' + map)
  .replace('FIT_IMAGE', () => 'data:image/png;base64,' + fit)
  .replace('Three.js license', 'Rendering licenses')
  .replace('<!-- license -->', () => [license, ...lightingLicenses].join('\n\n').replaceAll('&', '&amp;').replaceAll('<', '&lt;')));
